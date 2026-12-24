//! The gateway (D-67): while it is on, the Zwift controller's buttons go to another training app
//! over the network, on this device or another one. It speaks OpenBikeControl
//! (`velo_ble::obc`) in two ways, each on its own port: plainly, and inside Wahoo's Direct
//! Connect (`velo_ble::dircon`), which TrainingPeaks Virtual looks for.
//!
//! The trainer and the heart-rate strap are disconnected meanwhile, so the other app can have
//! them, and come back when the gateway stops or a ride is opened. Buttons are translated here
//! rather than in the page, which Android slows down behind another app.
//!
//! `gateway:status` tells the page ([`GatewayStatus`]).

use crate::devices::{self, Kind, Remembered};
use crate::phone::{self, Msg, Service};
use crate::storage::Db;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::async_runtime::{self, JoinHandle};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use velo_ble::obc::{self, AppInfo, ButtonTable, Reader, Sender};
use velo_ble::{dircon, zwift::Buttons};

/// Preferred ports; another free one is used when taken, and announced either way.
const PORT_PLAIN: u16 = 36870;
const PORT_DIRCON: u16 = 36871;
/// Connections served at once, per port.
const MAX_CLIENTS: usize = 4;

#[derive(Serialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct GatewayStatus {
    on: bool,
    /// The name to look for in the other app.
    name: String,
    /// The connected apps; one that didn't say its name has an empty `id`.
    apps: Vec<AppInfo>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Protocol {
    Plain,
    Dircon,
}

/// What the connections share.
struct Hub {
    messages: broadcast::Sender<Vec<u8>>,
    apps: Mutex<BTreeMap<u64, AppInfo>>,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Hub {
    fn new(changed: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Hub { messages: broadcast::channel(64).0, apps: Mutex::default(), changed: Box::new(changed) })
    }

    fn set(&self, client: u64, info: AppInfo) {
        lock(&self.apps).insert(client, info);
        (self.changed)();
    }
}

/// A connection in the list of apps, for as long as it lives.
struct Present(Arc<Hub>, u64);

impl Drop for Present {
    fn drop(&mut self) {
        lock(&self.0.apps).remove(&self.1);
        (self.0.changed)();
    }
}

struct Running {
    name: String,
    hub: Arc<Hub>,
    table: ButtonTable,
    sender: Sender,
    servers: Vec<JoinHandle<()>>,
    lent: Vec<Remembered>,
    #[cfg(not(target_os = "android"))]
    mdns: Option<mdns_sd::ServiceDaemon>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.servers.iter().for_each(|s| s.abort());
        #[cfg(not(target_os = "android"))]
        if let Some(d) = self.mdns.take() {
            let _ = d.shutdown(); // says goodbye on the network first
        }
    }
}

/// Managed state: the gateway while it runs.
#[derive(Default)]
pub struct Gateway {
    running: Mutex<Option<Running>>,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn current(app: &AppHandle) -> GatewayStatus {
    match lock(&app.state::<Gateway>().running).as_ref() {
        Some(r) => GatewayStatus { on: true, name: r.name.clone(), apps: lock(&r.hub.apps).values().cloned().collect() },
        None => GatewayStatus::default(),
    }
}

fn tell(app: &AppHandle) {
    let _ = app.emit("gateway:status", current(app));
}

/// The buttons now held on the controller (every notification, and none once it is gone).
pub fn held(app: &AppHandle, held: Buttons) {
    if let Some(r) = lock(&app.state::<Gateway>().running).as_mut()
        && let Some(m) = r.sender.update(held, &r.table)
    {
        let _ = r.hub.messages.send(m); // nobody connected is fine
    }
}

/// Stop the gateway if it runs, and take the trainer and the strap back.
pub fn stop(app: &AppHandle) {
    let Some(mut r) = lock(&app.state::<Gateway>().running).take() else { return };
    let lent = std::mem::take(&mut r.lent);
    drop(r);
    phone::send(app, Msg::ShareStop);
    devices::give_back(app, lent);
    tell(app);
}

async fn listen(port: u16) -> Result<TcpListener, String> {
    match TcpListener::bind(("0.0.0.0", port)).await {
        Ok(l) => Ok(l),
        Err(_) => TcpListener::bind(("0.0.0.0", 0)).await.map_err(|e| format!("No network port to listen on: {e}")),
    }
}

async fn serve(listener: TcpListener, protocol: Protocol, hub: Arc<Hub>) {
    // dropped with this task, which ends its connections
    let mut clients = tokio::task::JoinSet::new();
    let mut n = protocol as u64;
    loop {
        let stream = match listener.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                log::warn!("gateway: accept: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                continue;
            }
        };
        while clients.try_join_next().is_some() {}
        if clients.len() >= MAX_CLIENTS {
            continue;
        }
        n += 2; // the two protocols never share a number
        let (hub, id) = (hub.clone(), n);
        clients.spawn(async move {
            if let Err(e) = client(stream, protocol, hub, id).await {
                log::info!("gateway: an app left: {e}");
            }
        });
    }
}

/// One connected app: answers it, and passes the buttons on.
async fn client(mut stream: TcpStream, protocol: Protocol, hub: Arc<Hub>, id: u64) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut messages = hub.messages.subscribe();
    hub.set(id, AppInfo { id: String::new(), version: String::new(), actions: vec![] });
    let _present = Present(hub.clone(), id);
    let mut session = dircon::Session::default();
    let mut reader = Reader::default();
    if protocol == Protocol::Plain {
        stream.write_all(&obc::ready_message()).await?;
    }
    let mut buf = [0u8; 1024];
    loop {
        tokio::select! {
            read = stream.read(&mut buf) => {
                let n = read?;
                if n == 0 {
                    return Ok(());
                }
                let info = match protocol {
                    Protocol::Plain => reader.feed(&buf[..n]),
                    Protocol::Dircon => {
                        let (answer, info) = session.feed(&buf[..n]);
                        stream.write_all(&answer).await?;
                        info
                    }
                };
                if let Some(info) = info {
                    log::info!("gateway: {} {} connected", info.id, info.version);
                    hub.set(id, info);
                    // TrainingPeaks Virtual waits for a first message to show the controller
                    let hello = obc::buttons_message(&[]);
                    stream.write_all(&match protocol {
                        Protocol::Plain => hello,
                        Protocol::Dircon => dircon::notification(&hello),
                    }).await?;
                }
            }
            m = messages.recv() => match m {
                Ok(m) if protocol == Protocol::Plain => stream.write_all(&m).await?,
                Ok(m) if session.listening => stream.write_all(&dircon::notification(&m)).await?,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            }
        }
    }
}

/// What to announce. The name and ids tell two installs apart without naming the rider's device.
fn services(device_id: &str, plain: u16, dircon: u16) -> (String, Vec<Service>) {
    let hash = device_id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let name = format!("BikeTo {:04X}", hash & 0xffff);
    let b = hash.to_be_bytes();
    // 02 = an address made up locally
    let mac = format!("02:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", b[3], b[4], b[5], b[6], b[7]);
    let uuid = obc::SERVICE.to_string();
    let for_dircon = BTreeMap::from([("ble-service-uuids", uuid.clone()), ("mac-address", mac), ("serial-number", format!("{:010}", hash % 10_000_000_000))]);
    let for_plain = BTreeMap::from([
        ("version", "1".to_string()),
        ("id", format!("{hash:016x}")),
        ("name", name.clone()),
        ("service-uuids", uuid),
        ("manufacturer", "BikeTo".to_string()),
        ("model", "Zwift controller".to_string()),
    ]);
    let list = vec![
        Service { name: name.clone(), kind: "_wahoo-fitness-tnp._tcp", port: dircon, txt: for_dircon },
        Service { name: name.clone(), kind: "_openbikecontrol._tcp", port: plain, txt: for_plain },
    ];
    (name, list)
}

#[cfg(not(target_os = "android"))]
fn announce(services: &[Service]) -> Result<mdns_sd::ServiceDaemon, mdns_sd::Error> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    daemon.set_service_name_len_max(30)?; // Wahoo's is longer than the 15 characters allowed
    daemon.disable_interface(mdns_sd::IfKind::IPv6)?; // the ports listen on IPv4
    for s in services {
        let host = format!("{}.local.", s.name.replace(' ', "-").to_lowercase());
        let txt: Vec<(&str, &str)> = s.txt.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let info = mdns_sd::ServiceInfo::new(&format!("{}.local.", s.kind), &s.name, &host, "", s.port, &txt[..])?.enable_addr_auto();
        daemon.register(info)?;
    }
    Ok(daemon)
}

#[tauri::command]
pub fn gateway_status(app: AppHandle) -> GatewayStatus {
    current(&app)
}

/// Send the controller's buttons to other apps, as `table` says, until stopped.
#[tauri::command]
pub async fn gateway_start(app: AppHandle, table: ButtonTable) -> Result<GatewayStatus, String> {
    let gateway = app.state::<Gateway>();
    let _one = gateway.starting.lock().await;
    if lock(&gateway.running).is_some() {
        return Ok(current(&app));
    }
    if app.state::<crate::ride::Rides>().loaded() {
        return Err("Leave your ride first: it uses the controller.".into());
    }
    if !phone::local_network(&app).await {
        return Err("BikeTo needs access to the local network to reach the other app. Allow it in Android's app settings.".into());
    }
    let (plain, dircon) = (listen(PORT_PLAIN).await?, listen(PORT_DIRCON).await?);
    let port = |l: &TcpListener| l.local_addr().map(|a| a.port()).map_err(|e| e.to_string());
    let id = crate::sync::device(&app.state::<Db>()).id;
    let (name, services) = services(&id, port(&plain)?, port(&dircon)?);
    #[cfg(not(target_os = "android"))]
    let mdns = Some(announce(&services).map_err(|e| format!("Cannot announce the controller on the network: {e}"))?);

    let mut lent = vec![];
    for kind in [Kind::Trainer, Kind::HeartRate] {
        lent.extend(devices::lend(&app, kind).await);
    }
    let hub = Hub::new({
        let app = app.clone();
        // not from here: the caller may hold a lock
        move || {
            let app = app.clone();
            async_runtime::spawn(async move { tell(&app) });
        }
    });
    let servers = vec![
        async_runtime::spawn(serve(plain, Protocol::Plain, hub.clone())),
        async_runtime::spawn(serve(dircon, Protocol::Dircon, hub.clone())),
    ];
    *lock(&gateway.running) = Some(Running {
        name: name.clone(),
        hub,
        table,
        sender: Sender::default(),
        servers,
        lent,
        #[cfg(not(target_os = "android"))]
        mdns,
    });
    phone::send(&app, Msg::ShareStart { name, services });
    // a ride opened meanwhile wins
    if app.state::<crate::ride::Rides>().loaded() {
        stop(&app);
    }
    tell(&app);
    Ok(current(&app))
}

#[tauri::command]
pub fn gateway_stop(app: AppHandle) {
    stop(&app);
}

/// Use another button table from now on, if the gateway runs.
#[tauri::command]
pub fn gateway_buttons(gateway: State<'_, Gateway>, table: ButtonTable) {
    if let Some(r) = lock(&gateway.running).as_mut() {
        r.table = table;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn read(s: &mut TcpStream, n: usize) -> Vec<u8> {
        let mut b = vec![0; n];
        tokio::time::timeout(Duration::from_secs(5), s.read_exact(&mut b)).await.expect("in time").unwrap();
        b
    }

    async fn until(what: impl Fn() -> bool) {
        for _ in 0..200 {
            if what() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened");
    }

    #[test]
    fn an_app_on_each_port_gets_the_buttons() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let hub = Hub::new(|| {});
            let (plain, dircon) = (TcpListener::bind("127.0.0.1:0").await.unwrap(), TcpListener::bind("127.0.0.1:0").await.unwrap());
            let (at_plain, at_dircon) = (plain.local_addr().unwrap(), dircon.local_addr().unwrap());
            let servers = [tokio::spawn(serve(plain, Protocol::Plain, hub.clone())), tokio::spawn(serve(dircon, Protocol::Dircon, hub.clone()))];

            let mut a = TcpStream::connect(at_plain).await.unwrap();
            assert_eq!(read(&mut a, 3).await, obc::ready_message());
            a.write_all(&[4, 1, 1, b'p', 1, b'1', 1, 0x01]).await.unwrap();
            assert_eq!(read(&mut a, 1).await, [1]);

            let mut b = TcpStream::connect(at_dircon).await.unwrap();
            let subscribe = [&[1, 5, 1, 0, 0, 17], &obc::BUTTON_STATE.as_bytes()[..], &[1]].concat();
            b.write_all(&subscribe).await.unwrap();
            assert_eq!(read(&mut b, 22).await[..6], [1, 5, 1, 0, 0, 16]);
            until(|| lock(&hub.apps).len() == 2).await;
            assert!(lock(&hub.apps).values().any(|i| i.id == "p"));

            hub.messages.send(vec![1, 1, 1]).unwrap();
            assert_eq!(read(&mut a, 3).await, [1, 1, 1]);
            assert_eq!(read(&mut b, 25).await[22..], [1, 1, 1]);

            drop(a);
            until(|| lock(&hub.apps).len() == 1).await;
            servers.iter().for_each(|s| s.abort());
            until(|| lock(&hub.apps).is_empty()).await;
        });
    }

    #[test]
    fn announced_without_the_device_id() {
        let id = "01JZZZZZZZZZZZZZZZZZZZZZZZ";
        let (name, s) = services(id, 1, 2);
        assert!(name.starts_with("BikeTo ") && name.len() == 11, "{name}");
        assert_eq!((s[0].kind, s[0].port, s[1].kind, s[1].port), ("_wahoo-fitness-tnp._tcp", 2, "_openbikecontrol._tcp", 1));
        assert_eq!(s[0].txt["ble-service-uuids"], "d273f680-d548-419d-b9d1-fa0472345229");
        assert!(!format!("{s:?}").contains(id));
        assert_ne!(services("another", 1, 2).0, name);
    }

    /// Announces itself on the real network for 20 s, to look at with `avahi-browse -rt`.
    #[test]
    #[ignore]
    #[cfg(not(target_os = "android"))]
    fn announce_for_real() {
        let _d = announce(&services("test", PORT_PLAIN, PORT_DIRCON).1).unwrap();
        std::thread::sleep(Duration::from_secs(20));
    }
}
