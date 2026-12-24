//! Bluetooth devices: scanning, the FTMS trainer, the Zwift controller and the heart rate
//! strap, plus a simulated trainer and strap for development without hardware.
//!
//! Byte formats and the simulator models come from `velo-ble`; this module only moves bytes
//! through `tauri-plugin-blec` (btleplug on desktop, its own Kotlin backend on Android) and
//! turns notifications into events for the UI:
//!  - `trainer:data`      [`velo_ble::ftms::BikeData`]
//!  - `hr:data`           [`HeartRate`] every heart rate measurement (strap or simulated)
//!  - `controller:button` `{ button }` once per press
//!  - `controller:battery` `{ percent }` from the Zwift battery message or the Battery service
//!  - `trainer:control`   `{ op, reply }` every control point answer (diagnostics)
//!  - `trainer:status`    `{ text }` every Fitness Machine Status notification (diagnostics)
//!  - `device:status`     [`Status`]
//!
//! Each device kind has at most one *wanted* device. An unexpected disconnect of the wanted
//! device starts a reconnect loop with [`backoff`] that redoes the whole setup (FTMS control
//! and start, subscriptions, the Zwift handshake) until it succeeds or the user disconnects.
//! Every trainer (re)connect bumps [`Devices::trainer_ready`] so the ride task re-sends its
//! current target. Simulated devices use addresses starting with `sim:` and go
//! through the same paths (`trainer:data`, `hr:data`, [`write_target`]) as real ones.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::async_runtime::{self, JoinHandle};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_blec::models::{BleDevice, CharProps, ScanFilter, WriteType};
use tauri_plugin_blec::{Handler, OnDisconnectHandler};
use tokio::sync::{mpsc, watch, Mutex};
use velo_ble::ftms::{self, BikeData, PowerRange, Reply, Target};
use velo_ble::zwift::{self, Model, PressDetector};
use velo_ble::{battery, hr, sim};

/// How long to wait for the trainer to answer a control point write while connecting.
const REPLY_CONNECT: Duration = Duration::from_millis(1500);
/// How long to wait for the answer to a target during a ride.
const REPLY_RIDE: Duration = Duration::from_millis(600);
/// Simulated trainer data rate.
const SIM_TICK: Duration = Duration::from_millis(250);
/// Simulated heart rate rate.
const SIM_HR_TICK: Duration = Duration::from_secs(1);
/// Trainer data older than this is ignored by the simulated strap.
const SIM_STALE: Duration = Duration::from_secs(3);

/// Addresses starting with this are simulated devices: `sim:trainer` for `trainer_connect`
/// and `sim:hr` for `hr_connect` (any suffix works).
const SIM_PREFIX: &str = "sim:";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Trainer,
    Controller,
    HeartRate,
}

impl Kind {
    fn index(self) -> usize {
        self as usize
    }
}

/// Connection state reported in [`Status`].
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum LinkState {
    Connected,
    /// First connection (explicit connect, or restoring the remembered device at launch).
    Connecting,
    /// The device dropped; retrying with [`backoff`].
    Reconnecting,
    Disconnected,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    address: String,
    name: String,
    kind: Kind,
    rssi: Option<i16>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    kind: Kind,
    connected: bool,
    name: String,
    /// Trainer only: whether the trainer refused control (another app may hold it).
    denied: bool,
    state: LinkState,
    address: String,
    simulated: bool,
}

/// `hr:data` payload.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeartRate {
    bpm: u16,
    /// RR intervals in ms, when the strap sends them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rr: Vec<f64>,
}

/// A device to reconnect at launch (remembered by the frontend).
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Remembered {
    kind: Kind,
    address: String,
    name: String,
}

/// Delay before reconnect attempt `attempt` (0-based): 1, 2, 5, 10 s, then every 10 s.
pub fn backoff(attempt: u32) -> Duration {
    const STEPS: [u64; 4] = [1, 2, 5, 10];
    Duration::from_secs(STEPS[(attempt as usize).min(STEPS.len() - 1)])
}

fn is_sim(address: &str) -> bool {
    address.starts_with(SIM_PREFIX)
}

/// A background task that stops when dropped.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum TrainerIo {
    Ble { address: String, range: PowerRange, replies: mpsc::UnboundedReceiver<(u8, Reply)> },
    Sim { goal: Arc<StdMutex<sim::Goal>>, _task: Task },
}

enum Io {
    Ble(String),
    Sim { _task: Task },
}

/// A live connection; `conn` tells it apart from earlier and later ones.
struct Held<T> {
    conn: u64,
    io: T,
}

struct Want {
    address: String,
    name: String,
    epoch: u64,
}

/// Per kind: the device the user wants, and which connection to it is live.
#[derive(Default)]
struct Slot {
    want: Option<Want>,
    live: Option<u64>,
}

pub struct Devices {
    trainer: Mutex<Option<Held<TrainerIo>>>,
    controller: Mutex<Option<Held<Io>>>,
    hr: Mutex<Option<Held<Io>>>,
    slots: StdMutex<[Slot; 3]>,
    next_id: AtomicU64,
    /// Latest trainer data and when it arrived, for the ride engine (`ride.rs`).
    latest: StdMutex<Option<(Instant, BikeData)>>,
    /// Latest heart rate from the strap and when it arrived.
    latest_hr: StdMutex<Option<(Instant, u16)>>,
    /// Bumped after every trainer (re)connect.
    trainer_ready: watch::Sender<u64>,
}

impl Default for Devices {
    fn default() -> Self {
        Devices {
            trainer: Mutex::default(),
            controller: Mutex::default(),
            hr: Mutex::default(),
            slots: StdMutex::default(),
            next_id: AtomicU64::new(1),
            latest: StdMutex::default(),
            latest_hr: StdMutex::default(),
            trainer_ready: watch::Sender::new(0),
        }
    }
}

fn lock<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Devices {
    /// The latest trainer data and when it arrived (monotonic clock).
    pub fn latest_bike_data(&self) -> Option<(Instant, BikeData)> {
        *lock(&self.latest)
    }

    /// The latest heart rate from the strap and when it arrived (monotonic clock).
    pub fn latest_hr(&self) -> Option<(Instant, u16)> {
        *lock(&self.latest_hr)
    }

    /// Changes after every trainer (re)connect, once the trainer is ready for targets.
    pub fn trainer_ready(&self) -> watch::Receiver<u64> {
        self.trainer_ready.subscribe()
    }

    /// Is the trainer's link up right now.
    pub fn trainer_connected(&self) -> bool {
        self.slots()[Kind::Trainer.index()].live.is_some()
    }

    fn id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn slots(&self) -> MutexGuard<'_, [Slot; 3]> {
        lock(&self.slots)
    }

    /// Make this the wanted device of `kind`, forgetting any other. Returns its epoch.
    fn want(&self, kind: Kind, address: &str, name: &str) -> u64 {
        let epoch = self.id();
        let mut slots = self.slots();
        slots[kind.index()] = Slot { want: Some(Want { address: address.into(), name: name.into(), epoch }), live: None };
        epoch
    }

    /// Like [`Self::want`], but only if nothing is wanted for `kind` yet.
    fn want_if_none(&self, kind: Kind, address: &str, name: &str) -> Option<u64> {
        let epoch = self.id();
        let mut slots = self.slots();
        let slot = &mut slots[kind.index()];
        if slot.want.is_some() {
            return None;
        }
        *slot = Slot { want: Some(Want { address: address.into(), name: name.into(), epoch }), live: None };
        Some(epoch)
    }

    /// Stop wanting `kind` (all epochs, or only `epoch`). Returns the forgotten name.
    fn unwant(&self, kind: Kind, epoch: Option<u64>) -> Option<String> {
        let mut slots = self.slots();
        let slot = &mut slots[kind.index()];
        if epoch.is_some_and(|e| slot.want.as_ref().is_none_or(|w| w.epoch != e)) {
            return None;
        }
        slot.live = None;
        slot.want.take().map(|w| w.name)
    }

    /// The wanted device of `kind` as `(address, name)`, if it still has this epoch.
    fn wanted(&self, kind: Kind, epoch: u64) -> Option<(String, String)> {
        let slots = self.slots();
        slots[kind.index()].want.as_ref().filter(|w| w.epoch == epoch).map(|w| (w.address.clone(), w.name.clone()))
    }

    fn other(&self, kind: Kind) -> &Mutex<Option<Held<Io>>> {
        match kind {
            Kind::HeartRate => &self.hr,
            _ => &self.controller,
        }
    }

    /// Take the link of `kind` (any, or only connection `conn`) and return its BLE address.
    /// Simulated links stop when dropped here.
    async fn take_link(&self, kind: Kind, conn: Option<u64>) -> Option<String> {
        let matches = |c: u64| conn.is_none_or(|x| x == c);
        if kind == Kind::Trainer {
            let mut slot = self.trainer.lock().await;
            if !slot.as_ref().is_some_and(|h| matches(h.conn)) {
                return None;
            }
            match slot.take()?.io {
                TrainerIo::Ble { address, .. } => Some(address),
                TrainerIo::Sim { .. } => None,
            }
        } else {
            let mut slot = self.other(kind).lock().await;
            if !slot.as_ref().is_some_and(|h| matches(h.conn)) {
                return None;
            }
            match slot.take()?.io {
                Io::Ble(address) => Some(address),
                Io::Sim { .. } => None,
            }
        }
    }

    /// Drop the link of `kind` and disconnect it. Call after [`Self::want`] or
    /// [`Self::unwant`], so its disconnect handler doesn't start reconnecting.
    async fn drop_link(&self, kind: Kind) {
        if let Some(address) = self.take_link(kind, None).await
            && let Ok(h) = tauri_plugin_blec::get_handler()
        {
            let _ = h.disconnect_device(&address).await;
        }
    }
}

/// The BLE handler. On Android it is set up only once the app is ready, so wait for it.
async fn handler() -> Result<&'static Handler, String> {
    for _ in 0..50 {
        if let Ok(h) = tauri_plugin_blec::get_handler() {
            return Ok(h);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tauri_plugin_blec::get_handler().map_err(|e| e.to_string())
}

fn classify(d: &BleDevice) -> Option<(Kind, String)> {
    let zwift_data = d.manufacturer_data.get(&zwift::COMPANY_ID);
    if zwift::is_controller(&d.services, zwift_data.is_some()) {
        let model = Model::from_type_byte(zwift_data.and_then(|m| m.first().copied()));
        if !model.connectable() {
            return None;
        }
        let name = if model == Model::Unknown && !d.name.is_empty() { d.name.clone() } else { model.label().into() };
        return Some((Kind::Controller, name));
    }
    let name = if d.name.is_empty() { d.address.clone() } else { d.name.clone() };
    if d.services.contains(&ftms::SERVICE) {
        Some((Kind::Trainer, name))
    } else if d.services.contains(&hr::SERVICE) {
        Some((Kind::HeartRate, name))
    } else {
        None
    }
}

fn status(app: &AppHandle, kind: Kind, state: LinkState, name: &str, address: &str, denied: bool) {
    let s = Status {
        kind,
        connected: state == LinkState::Connected,
        name: name.into(),
        denied,
        state,
        address: address.into(),
        simulated: is_sim(address),
    };
    let _ = app.emit("device:status", s);
}

fn on_bike_data(app: &AppHandle, d: BikeData) {
    *lock(&app.state::<Devices>().latest) = Some((Instant::now(), d));
    let _ = app.emit("trainer:data", d);
}

fn on_heart_rate(app: &AppHandle, bpm: u16, rr: Vec<f64>) {
    *lock(&app.state::<Devices>().latest_hr) = Some((Instant::now(), bpm));
    let _ = app.emit("hr:data", HeartRate { bpm, rr });
}

/// Runs when blec drops a link, whether we asked for it or not. Only the live connection
/// of a still wanted device starts reconnecting; explicit disconnects clear `live` first.
fn on_disconnect(app: &AppHandle, kind: Kind, epoch: u64, conn: u64, name: String) -> OnDisconnectHandler {
    let app = app.clone();
    OnDisconnectHandler::from_sync(move || {
        let devices = app.state::<Devices>();
        let reconnect = {
            let mut slots = devices.slots();
            let slot = &mut slots[kind.index()];
            if slot.live != Some(conn) {
                return;
            }
            slot.live = None;
            slot.want.as_ref().is_some_and(|w| w.epoch == epoch)
        };
        if kind == Kind::Controller {
            crate::gateway::held(&app, zwift::Buttons::default());
        }
        if !reconnect {
            return;
        }
        log::warn!("{kind:?} {name} disconnected; reconnecting");
        let app = app.clone();
        async_runtime::spawn(async move {
            app.state::<Devices>().take_link(kind, Some(conn)).await;
            keep_connected(app, kind, epoch, true).await;
        });
    })
}

/// Connect the wanted device of `kind` until it works or it is no longer wanted.
/// `after_drop`: the device was connected and dropped, so wait before the first attempt.
async fn keep_connected(app: AppHandle, kind: Kind, epoch: u64, after_drop: bool) {
    let state = if after_drop { LinkState::Reconnecting } else { LinkState::Connecting };
    let mut attempt = 0u32;
    loop {
        let Some((address, name)) = app.state::<Devices>().wanted(kind, epoch) else { return };
        status(&app, kind, state, &name, &address, false);
        if after_drop || attempt > 0 {
            tokio::time::sleep(backoff(attempt.saturating_sub(u32::from(!after_drop)))).await;
            if app.state::<Devices>().wanted(kind, epoch).is_none() {
                return;
            }
        }
        match connect_kind(&app, kind, &address, &name, epoch).await {
            Ok(_) => return,
            Err(e) => log::info!("{kind:?} {name}: connect attempt {} failed: {e}", attempt + 1),
        }
        attempt = attempt.saturating_add(1);
    }
}

/// What a successful setup produced, before it is committed.
enum Prepared {
    Trainer(TrainerIo, bool),
    Other(Io),
}

/// Connect and set up one device, then make it the live connection of `kind` if it is still
/// wanted with `epoch`. Returns whether the trainer refused control.
async fn connect_kind(app: &AppHandle, kind: Kind, address: &str, name: &str, epoch: u64) -> Result<bool, String> {
    let devices = app.state::<Devices>();
    let conn = devices.id();
    let prepared = if is_sim(address) {
        match kind {
            Kind::Trainer => Prepared::Trainer(sim_trainer(app), false),
            Kind::HeartRate => Prepared::Other(Io::Sim { _task: sim_hr(app) }),
            Kind::Controller => return Err("there is no simulated controller".into()),
        }
    } else {
        let h = handler().await?;
        let closer = on_disconnect(app, kind, epoch, conn, name.to_string());
        let setup = match kind {
            Kind::Trainer => setup_trainer(app, h, address, name, closer).await.map(|(io, d)| Prepared::Trainer(io, d)),
            Kind::Controller => setup_controller(app, h, address, closer).await.map(|()| Prepared::Other(Io::Ble(address.into()))),
            Kind::HeartRate => setup_hr(app, h, address, closer).await.map(|()| Prepared::Other(Io::Ble(address.into()))),
        };
        match setup {
            Ok(p) => p,
            Err(e) => {
                // the link may be up with half a setup: drop it so the next attempt starts clean
                if h.is_device_connected(address) {
                    let _ = h.disconnect_device(address).await;
                }
                return Err(e);
            }
        }
    };

    // Commit while holding the link slot: an explicit connect or disconnect changes the
    // wanted device first and then takes the link, so it either sees this one or makes it stale.
    let denied = match prepared {
        Prepared::Trainer(io, denied) => {
            let mut slot = devices.trainer.lock().await;
            commit(app, kind, address, epoch, conn).await?;
            *slot = Some(Held { conn, io });
            denied
        }
        Prepared::Other(io) => {
            let mut slot = devices.other(kind).lock().await;
            commit(app, kind, address, epoch, conn).await?;
            *slot = Some(Held { conn, io });
            false
        }
    };

    // the link may have dropped between setup and commit, when nobody would have noticed
    if !is_sim(address) && !handler().await?.is_device_connected(address) {
        let took = {
            let mut slots = devices.slots();
            let slot = &mut slots[kind.index()];
            let took = slot.live == Some(conn);
            if took {
                slot.live = None;
            }
            took
        };
        if took {
            devices.take_link(kind, Some(conn)).await;
            return Err("disconnected during setup".into());
        }
        return Ok(denied); // its disconnect handler is reconnecting already
    }

    status(app, kind, LinkState::Connected, name, address, denied);
    if kind == Kind::Trainer {
        devices.trainer_ready.send_modify(|n| *n = n.wrapping_add(1));
    }
    Ok(denied)
}

/// Mark connection `conn` live if `epoch` is still wanted; otherwise disconnect it.
async fn commit(app: &AppHandle, kind: Kind, address: &str, epoch: u64, conn: u64) -> Result<(), String> {
    let devices = app.state::<Devices>();
    let wanted_address = {
        let mut slots = devices.slots();
        let slot = &mut slots[kind.index()];
        match &slot.want {
            Some(w) if w.epoch == epoch => {
                slot.live = Some(conn);
                return Ok(());
            }
            w => w.as_ref().map(|w| w.address.clone()),
        }
    };
    // superseded: a simulated link stops when dropped; a BLE one is disconnected unless the
    // device wanted now is the same one
    if !is_sim(address)
        && wanted_address.as_deref() != Some(address)
        && let Ok(h) = tauri_plugin_blec::get_handler()
    {
        let _ = h.disconnect_device(address).await;
    }
    Err("connection superseded".into())
}

/// Connect from a user action: forget the previous device of `kind` and connect this one
/// once. On failure the device is no longer wanted and the error goes back to the UI.
async fn connect_explicit(app: &AppHandle, kind: Kind, address: String, name: String) -> Result<bool, String> {
    let devices = app.state::<Devices>();
    let epoch = devices.want(kind, &address, &name);
    devices.drop_link(kind).await;
    status(app, kind, LinkState::Connecting, &name, &address, false);
    match connect_kind(app, kind, &address, &name, epoch).await {
        Ok(denied) => Ok(denied),
        Err(e) => {
            if devices.unwant(kind, Some(epoch)).is_some() {
                status(app, kind, LinkState::Disconnected, &name, &address, false);
            }
            Err(e)
        }
    }
}

/// Scan for trainers, heart rate straps and Zwift controllers.
#[tauri::command]
pub async fn ble_scan(seconds: u64) -> Result<Vec<Found>, String> {
    if !tauri_plugin_blec::check_permissions(true).await.map_err(|e| e.to_string())? {
        return Err("Bluetooth permission denied".into());
    }
    let h = handler().await?;
    let (tx, mut rx) = mpsc::channel(4);
    h.discover(Some(tx), seconds.clamp(1, 30) * 1000, ScanFilter::None, false)
        .await
        .map_err(|e| e.to_string())?;
    // each message is the full list so far; the channel closes when the scan ends
    let mut latest = vec![];
    while let Some(devices) = rx.recv().await {
        latest = devices;
    }
    let mut found: Vec<Found> = latest
        .iter()
        .filter_map(|d| {
            classify(d).map(|(kind, name)| Found { address: d.address.clone(), name, kind, rssi: d.rssi })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.rssi.unwrap_or(i16::MIN)));
    Ok(found)
}

/// Write to the control point and wait (at most `wait`) for the trainer's answer.
async fn command(
    h: &'static Handler,
    address: &str,
    replies: &mut mpsc::UnboundedReceiver<(u8, Reply)>,
    bytes: &[u8],
    wait: Duration,
) -> Result<Reply, String> {
    while replies.try_recv().is_ok() {} // drop stale replies
    h.send_data_to(address, ftms::CONTROL_POINT, Some(ftms::SERVICE), bytes, WriteType::WithResponse)
        .await
        .map_err(|e| e.to_string())?;
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(deadline, replies.recv()).await {
            Ok(Some((op, reply))) if op == bytes[0] => return Ok(reply),
            Ok(Some(_)) => {} // answer to an earlier command
            Ok(None) | Err(_) => return Ok(Reply::Silent),
        }
    }
}

/// Connect an FTMS trainer, take control and stream its data.
async fn setup_trainer(
    app: &AppHandle,
    h: &'static Handler,
    address: &str,
    name: &str,
    closer: OnDisconnectHandler,
) -> Result<(TrainerIo, bool), String> {
    h.connect(address, closer, false).await.map_err(|e| e.to_string())?;

    // control point answers arrive as indications; they must be enabled before writing
    let (tx, mut replies) = mpsc::unbounded_channel();
    let cp_app = app.clone();
    h.subscribe_to(address, ftms::CONTROL_POINT, Some(ftms::SERVICE), move |v: Vec<u8>| {
        if let Some((op, reply)) = ftms::parse_cp_response(&v) {
            let _ = cp_app.emit("trainer:control", serde_json::json!({ "op": format!("0x{op:02x}"), "reply": reply }));
            let _ = tx.send((op, reply));
        }
    })
    .await
    .map_err(|e| format!("FTMS control point unavailable: {e}"))?;

    // machine status confirms targets ("target power changed to …"); optional, diagnostics only
    let status_app = app.clone();
    if let Err(e) = h
        .subscribe_to(address, ftms::MACHINE_STATUS, Some(ftms::SERVICE), move |v: Vec<u8>| {
            let _ = status_app.emit("trainer:status", serde_json::json!({ "text": ftms::describe_status(&v) }));
        })
        .await
    {
        log::info!("no fitness machine status: {e}");
    }

    // any answer keeps ERG: some firmware says "not permitted" and follows targets anyway
    let mut denied = command(h, address, &mut replies, &[ftms::OP_REQUEST_CONTROL], REPLY_CONNECT).await?
        == Reply::Denied;
    denied |= command(h, address, &mut replies, &[ftms::OP_START], REPLY_CONNECT).await? == Reply::Denied;
    if denied {
        log::warn!("trainer refused control; another app may hold it");
    }

    let range = match h.recv_data_from(address, ftms::SUPPORTED_POWER_RANGE, Some(ftms::SERVICE)).await {
        Ok(v) => PowerRange::parse(&v).unwrap_or_default(),
        Err(_) => PowerRange::default(),
    };
    log::info!("trainer {name}: power range {range:?}");

    let data_app = app.clone();
    h.subscribe_to(address, ftms::INDOOR_BIKE_DATA, Some(ftms::SERVICE), move |v: Vec<u8>| {
        if let Some(d) = ftms::parse_bike_data(&v) {
            on_bike_data(&data_app, d);
        }
    })
    .await
    .map_err(|e| e.to_string())?;

    Ok((TrainerIo::Ble { address: address.into(), range, replies }, denied))
}

/// Connect a Zwift controller and stream its button presses.
async fn setup_controller(app: &AppHandle, h: &'static Handler, address: &str, closer: OnDisconnectHandler) -> Result<(), String> {
    let conn = h.connect(address, closer, false).await.map_err(|e| e.to_string())?;

    let presses = Arc::new(StdMutex::new(PressDetector::default()));
    let button_app = app.clone();
    h.subscribe_to(address, zwift::ASYNC, None, move |v: Vec<u8>| {
        if let Some(percent) = zwift::battery(&v) {
            let _ = button_app.emit("controller:battery", serde_json::json!({ "percent": percent }));
        }
        let (pressed, held) = presses.lock().map(|mut p| (p.feed(&v), p.held())).unwrap_or_default();
        crate::gateway::held(&button_app, held);
        for button in pressed.iter() {
            let _ = button_app.emit("controller:button", serde_json::json!({ "button": button }));
        }
    })
    .await
    .map_err(|e| format!("controller button channel unavailable: {e}"))?;
    if let Err(e) = h.subscribe_to(address, zwift::SYNC_TX, None, |_: Vec<u8>| {}).await {
        log::warn!("controller sync channel unavailable: {e}");
    }

    // handshake: "RideOn" on sync RX, trying the write types the characteristic offers
    let props = conn
        .services()
        .await
        .map_err(|e| e.to_string())?
        .iter()
        .flat_map(|s| &s.characteristics)
        .find(|c| c.uuid == zwift::SYNC_RX)
        .map(|c| c.properties)
        .ok_or("controller has no handshake characteristic")?;
    let mut result = Err("no write type to try".to_string());
    for with_response in zwift::handshake_with_response(props.contains(CharProps::Write), props.contains(CharProps::WriteWithoutResponse)) {
        let wt = if with_response { WriteType::WithResponse } else { WriteType::WithoutResponse };
        result = h.send_data_to(address, zwift::SYNC_RX, None, zwift::RIDE_ON, wt).await.map_err(|e| e.to_string());
        if result.is_ok() {
            break;
        }
    }
    result.map_err(|e| format!("controller handshake failed: {e}"))?;

    // standard Battery service, if the controller has one: read now, then follow notifications
    if let Ok(v) = h.recv_data_from(address, battery::LEVEL, Some(battery::SERVICE)).await
        && let Some(percent) = battery::parse(&v)
    {
        let _ = app.emit("controller:battery", serde_json::json!({ "percent": percent }));
    }
    let battery_app = app.clone();
    let _ = h
        .subscribe_to(address, battery::LEVEL, Some(battery::SERVICE), move |v: Vec<u8>| {
            if let Some(percent) = battery::parse(&v) {
                let _ = battery_app.emit("controller:battery", serde_json::json!({ "percent": percent }));
            }
        })
        .await;
    Ok(())
}

/// Connect a heart rate strap and stream its measurements.
async fn setup_hr(app: &AppHandle, h: &'static Handler, address: &str, closer: OnDisconnectHandler) -> Result<(), String> {
    h.connect(address, closer, false).await.map_err(|e| e.to_string())?;
    let hr_app = app.clone();
    h.subscribe_to(address, hr::MEASUREMENT, Some(hr::SERVICE), move |v: Vec<u8>| {
        if let Some(m) = hr::parse_measurement(&v) {
            on_heart_rate(&hr_app, m.bpm, m.rr_ms);
        }
    })
    .await
    .map_err(|e| format!("heart rate measurement unavailable: {e}"))
}

/// Start the simulated trainer: trainer data at 4 Hz, following the last target.
fn sim_trainer(app: &AppHandle) -> TrainerIo {
    let goal = Arc::new(StdMutex::new(sim::Goal::Free));
    let shared = goal.clone();
    let app = app.clone();
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    let task = async_runtime::spawn(async move {
        let mut model = sim::Trainer::new(seed);
        let mut tick = tokio::time::interval(SIM_TICK);
        loop {
            tick.tick().await;
            let goal = *lock(&shared);
            on_bike_data(&app, model.step(goal, SIM_TICK.as_secs_f64()));
        }
    });
    TrainerIo::Sim { goal, _task: Task(task) }
}

/// Start the simulated strap: 1 Hz, drifting toward a heart rate derived from the latest power.
fn sim_hr(app: &AppHandle) -> Task {
    let app = app.clone();
    Task(async_runtime::spawn(async move {
        let mut heart = sim::Heart::default();
        let mut tick = tokio::time::interval(SIM_HR_TICK);
        loop {
            tick.tick().await;
            let power = app
                .state::<Devices>()
                .latest_bike_data()
                .filter(|(at, _)| at.elapsed() <= SIM_STALE)
                .and_then(|(_, d)| d.power_w)
                .map_or(0.0, f64::from);
            let bpm = heart.step(power, SIM_HR_TICK.as_secs_f64());
            on_heart_rate(&app, bpm, vec![60_000.0 / f64::from(bpm.max(1))]);
        }
    }))
}

/// Send a target and return the trainer's answer. If the trainer refuses because it no longer
/// grants us control, request control once more and retry. Also used by the ride task.
pub async fn write_target(devices: &Devices, target: Target) -> Result<Reply, String> {
    let mut slot = devices.trainer.lock().await;
    let t = slot.as_mut().ok_or("No trainer connected")?;
    let (address, range, replies) = match &mut t.io {
        TrainerIo::Sim { goal, .. } => {
            *lock(goal) = match target {
                Target::Watts(w) => sim::Goal::Erg(f64::from(PowerRange::default().clamp(w))),
                Target::Free => sim::Goal::Free,
            };
            return Ok(Reply::Success);
        }
        TrainerIo::Ble { address, range, replies } => (address, range, replies),
    };
    let h = handler().await?;
    let target = match target {
        Target::Watts(w) => Target::Watts(range.clamp(w)),
        free => free,
    };
    let bytes = target.bytes();
    let reply = command(h, address, replies, &bytes, REPLY_RIDE).await?;
    if reply != Reply::Denied {
        return Ok(reply);
    }
    log::warn!("target refused; requesting control again");
    command(h, address, replies, &[ftms::OP_REQUEST_CONTROL], REPLY_CONNECT).await?;
    command(h, address, replies, &bytes, REPLY_RIDE).await
}

/// Connect an FTMS trainer (or the simulated one at `sim:trainer`), take control and
/// stream its data. Returns whether the trainer refused control.
#[tauri::command]
pub async fn trainer_connect(app: AppHandle, address: String, name: String) -> Result<bool, String> {
    connect_explicit(&app, Kind::Trainer, address, name).await
}

/// Connect a Zwift controller and stream its button presses.
#[tauri::command]
pub async fn controller_connect(app: AppHandle, address: String, name: String) -> Result<(), String> {
    connect_explicit(&app, Kind::Controller, address, name).await.map(|_| ())
}

/// Connect a heart rate strap (or the simulated one at `sim:hr`) and stream `hr:data`.
#[tauri::command]
pub async fn hr_connect(app: AppHandle, address: String, name: String) -> Result<(), String> {
    connect_explicit(&app, Kind::HeartRate, address, name).await.map(|_| ())
}

/// Reconnect the devices remembered by the frontend (at launch). Kinds that already have a
/// device are left alone. Each one retries with [`backoff`] until it connects or the user
/// disconnects it.
#[tauri::command]
pub fn devices_restore(app: AppHandle, devices: State<'_, Devices>, remembered: Vec<Remembered>) {
    for r in remembered {
        if r.kind == Kind::Controller && is_sim(&r.address) {
            continue;
        }
        if let Some(epoch) = devices.want_if_none(r.kind, &r.address, &r.name) {
            async_runtime::spawn(keep_connected(app.clone(), r.kind, epoch, false));
        }
    }
}

/// Disconnect one device kind and stop reconnecting it.
#[tauri::command]
pub async fn device_disconnect(app: AppHandle, devices: State<'_, Devices>, kind: Kind) -> Result<(), String> {
    let name = devices.unwant(kind, None).unwrap_or_default();
    devices.drop_link(kind).await;
    if kind == Kind::HeartRate {
        lock(&devices.latest_hr).take();
    }
    if kind == Kind::Controller {
        crate::gateway::held(&app, zwift::Buttons::default());
    }
    status(&app, kind, LinkState::Disconnected, &name, "", false);
    Ok(())
}

/// Let another app have this device: disconnect it and return what [`give_back`] needs.
pub async fn lend(app: &AppHandle, kind: Kind) -> Option<Remembered> {
    let devices = app.state::<Devices>();
    let r = devices.slots()[kind.index()].want.as_ref().map(|w| Remembered { kind, address: w.address.clone(), name: w.name.clone() })?;
    devices.unwant(kind, None);
    devices.drop_link(kind).await;
    if kind == Kind::HeartRate {
        lock(&devices.latest_hr).take();
    }
    status(app, kind, LinkState::Disconnected, &r.name, "", false);
    Some(r)
}

/// Reconnect devices lent to another app, unless the rider connected another one meanwhile.
pub fn give_back(app: &AppHandle, lent: Vec<Remembered>) {
    devices_restore(app.clone(), app.state(), lent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_schedule() {
        let s: Vec<u64> = (0..7).map(|a| backoff(a).as_secs()).collect();
        assert_eq!(s, [1, 2, 5, 10, 10, 10, 10]);
        assert_eq!(backoff(u32::MAX), Duration::from_secs(10));
    }

    #[test]
    fn wanted_devices_and_epochs() {
        let d = Devices::default();
        let e1 = d.want(Kind::Trainer, "AA", "Kickr");
        assert_eq!(d.wanted(Kind::Trainer, e1), Some(("AA".into(), "Kickr".into())));
        assert_eq!(d.want_if_none(Kind::Trainer, "BB", "Other"), None, "already wanted");
        let e2 = d.want(Kind::Trainer, "BB", "Other");
        assert_ne!(e1, e2);
        assert_eq!(d.wanted(Kind::Trainer, e1), None, "an old reconnect loop stops");
        assert_eq!(d.unwant(Kind::Trainer, Some(e1)), None, "a stale failure doesn't forget the new device");
        assert_eq!(d.unwant(Kind::Trainer, Some(e2)), Some("Other".into()));
        assert_eq!(d.wanted(Kind::Trainer, e2), None);
        assert!(d.want_if_none(Kind::HeartRate, "sim:hr", "Sim").is_some());
        assert!(d.slots()[Kind::Trainer.index()].want.is_none(), "kinds are independent");
    }

    #[test]
    fn status_dto_is_additive() {
        let s = Status {
            kind: Kind::HeartRate,
            connected: false,
            name: "Strap".into(),
            denied: false,
            state: LinkState::Reconnecting,
            address: "AA".into(),
            simulated: false,
        };
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({ "kind": "heartRate", "connected": false, "name": "Strap", "denied": false,
                                "state": "reconnecting", "address": "AA", "simulated": false })
        );
        let hr = HeartRate { bpm: 140, rr: vec![] };
        assert_eq!(serde_json::to_value(&hr).unwrap(), serde_json::json!({ "bpm": 140 }));
        let r: Remembered = serde_json::from_value(serde_json::json!({ "kind": "trainer", "address": "sim:trainer", "name": "S" })).unwrap();
        assert_eq!(r.kind, Kind::Trainer);
        assert!(is_sim(&r.address));
    }
}
