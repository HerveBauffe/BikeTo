//! Garmin Connect (D-08, D-42): sign-in, the sync run and its commands.
//!
//! - `garmin-session.json` (OAuth tokens) and `garmin-state.json` (this device's sync
//!   state) are files in the app data folder, never records, never synced (D-22, D-42).
//! - `Activity.garminId` and `garminLink/{sessionId}` records are synced, so a second
//!   device doesn't re-create them.
//! - The run ([`run`]) is generic over [`GarminSource`]: [`Client`] in the app, a fake in
//!   the tests. One run at a time, never during a ride.

use crate::analytics::{self, ImportMeta};
use crate::ride::Rides;
use crate::settings::{self, RiderInput};
use crate::storage::{self, Db, Record};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};
use crate::plan::blocking;
use velo_core::wear::Bike;
use velo_core::activity::{Activity, Source};
use velo_core::analytics::Day;
use velo_core::threshold::{Metric, ThresholdSource};
use velo_core::plan::{PlannedSession, Role, SessionKind, SessionStatus};
use velo_core::workout::garmin_form;
use velo_sync::garmin::{
    self, content_hash, open_workout, plan_pull, reconcile, workout_to_garmin, CalendarOp, Client, Desired, GarminSource,
    Link, PullAction, Readiness, RemoteActivity, RemoteGear, Session, BIKETO_MARK, HALF_RANGE,
};

type Result<T> = std::result::Result<T, String>;

const DAY_MS: i64 = 86_400_000;
/// The first run pulls this far back before the connection.
const FIRST_PULL_DAYS: i64 = 90;
/// Later runs go back this far before the newest pulled start.
const REPULL_DAYS: i64 = 2;
/// Activity list page size.
const PAGE: u32 = 50;
/// At most this many pages per run (2 500 activities).
const MAX_PAGES: u32 = 50;
/// Pause between two downloads of the full history import.
pub const HISTORY_GAP_MS: u64 = 1000;
/// Weigh-ins of the last days looked at.
const WEIGHT_DAYS: i32 = 30;
/// Planned sessions sent to the calendar: today and the next 13 days.
const CALENDAR_DAYS: i32 = 14;
/// Workout list page size, and at most this many pages, for the orphan sweep.
const WORKOUT_PAGE: u32 = 100;
const MAX_WORKOUT_PAGES: u32 = 20;

/// Bumped on every sign-in start and finish; a running in-app ticket watcher stops when it changes.
static LOGIN_GEN: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Records and files

/// `garminLink/{sessionId}`: the Garmin workout BikeTo created for a planned session.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminLink {
    /// The session id.
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub workout_id: i64,
    pub schedule_id: Option<i64>,
    pub date: String,
    pub hash: String,
}

impl Record for GarminLink {
    const KIND: &'static str = "garminLink";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
}

/// `settings/garminOwner` (D-45): the device that runs Garmin sync. Written at every
/// sign-in and by `garmin_take_over`; a signed-in device that isn't the owner skips its
/// Garmin runs.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminOwner {
    pub updated_at: i64,
    pub device_id: String,
    pub device_name: String,
}

impl Record for GarminOwner {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "garminOwner".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

fn owner(db: &Db) -> Option<GarminOwner> {
    storage::get::<GarminOwner>(&db.conn(), "garminOwner").ok().flatten()
}

/// Make this device the Garmin owner.
pub fn take_ownership(db: &Db, now_ms: i64) -> Result<GarminOwner> {
    let d = crate::sync::device(db);
    let prev = owner(db).map_or(0, |o| o.updated_at);
    let o = GarminOwner { updated_at: stamp(now_ms, prev), device_id: d.id, device_name: d.name };
    storage::put(&db.conn(), &o)?;
    Ok(o)
}

/// After this device was renamed: rename it in the owner record when it is the owner.
pub fn rename_owner(db: &Db, d: &crate::sync::Device, now_ms: i64) -> Result<()> {
    match owner(db) {
        Some(o) if o.device_id == d.id && o.device_name != d.name => {
            let o = GarminOwner { updated_at: stamp(now_ms, o.updated_at), device_name: d.name.clone(), ..o };
            storage::put(&db.conn(), &o).map(|_| ())
        }
        _ => Ok(()),
    }
}

/// The owner's name when another device owns Garmin.
pub(crate) fn other_device(db: &Db) -> Option<String> {
    let me = crate::sync::device(db).id;
    owner(db).filter(|o| o.device_id != me).map(|o| o.device_name)
}

/// Before a run: `true` when this device may run Garmin sync (it owns it, or nobody
/// does yet, in which case it takes ownership).
pub(crate) fn may_run(db: &Db, now_ms: i64) -> Result<bool> {
    if owner(db).is_none() {
        take_ownership(db, now_ms)?;
        return Ok(true);
    }
    Ok(other_device(db).is_none())
}

impl GarminLink {
    fn link(&self) -> Link {
        Link {
            session_id: self.id.clone(),
            workout_id: self.workout_id,
            schedule_id: self.schedule_id,
            date: self.date.clone(),
            hash: self.hash.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarCounts {
    pub created: u32,
    /// Updated or moved.
    pub updated: u32,
    pub removed: u32,
    /// BikeTo workouts found in Garmin without a link (left over after a wipe), deleted.
    #[serde(default)]
    pub orphans: u32,
}

/// What a sync run did.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub at: i64,
    pub imported: u32,
    pub linked: u32,
    pub rpe_set: u32,
    /// Rides that got another bike from their Garmin gear (D-60).
    #[serde(default)]
    pub bikes_set: u32,
    /// Set when the rider weight changed.
    pub weight_kg: Option<f64>,
    /// Thresholds Garmin changed, readable ("FTP 290 W from Garmin"; D-51).
    #[serde(default)]
    pub thresholds: Vec<String>,
    /// Activities whose effective FTP or HR profile the thresholds step changed: the caller
    /// re-analyses them in the background. Not part of the stored or sent report.
    #[serde(skip)]
    pub impacted: std::collections::HashSet<String>,
    pub calendar: CalendarCounts,
    /// One readable line per problem, prefixed by its step.
    pub errors: Vec<String>,
}

fn yes() -> bool {
    true
}

/// The full history import (D-42): everything older than the regular pull.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryState {
    pub started_at: i64,
    /// `None` while it runs, or when it stopped before the end.
    pub finished_at: Option<i64>,
    pub imported: u32,
    /// Already stored, found out after the download.
    pub skipped: u32,
    /// No FIT file, or one that could not be read.
    #[serde(default)]
    pub failed: u32,
    /// Past FTP, max HR and LTHR values found in the files (D-51).
    #[serde(default)]
    pub thresholds: u32,
}

/// `garmin:history` payload.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryProgress {
    /// Activities seen in Garmin's list.
    pub listed: u32,
    /// Of `total` downloads (0 while listing).
    pub done: u32,
    pub total: u32,
}

/// `garmin-state.json`: this device's sync state.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminState {
    pub connected_at: i64,
    /// `connectedAt` − 90 days: the first pull goes back to here.
    pub pull_from: i64,
    /// Newest Garmin start seen; the next pull goes back to this − 2 days.
    #[serde(default)]
    pub newest_pulled: Option<i64>,
    #[serde(default)]
    pub last_sync_at: Option<i64>,
    #[serde(default)]
    pub last_result: Option<SyncReport>,
    #[serde(default)]
    pub auth_expired: bool,
    /// Date (ms) of the weigh-in last applied.
    #[serde(default)]
    pub last_weight_at: Option<i64>,
    #[serde(default)]
    pub readiness: Option<Readiness>,
    #[serde(default = "yes")]
    pub push_calendar: bool,
    /// The last full history import; `None` before the first.
    #[serde(default)]
    pub history: Option<HistoryState>,
    /// The gear matching ([`gear_map`]) every ride went through; `None` = all rides are
    /// due again.
    #[serde(default)]
    pub gear_applied: Option<GearMap>,
}

impl GarminState {
    pub fn new(now_ms: i64) -> Self {
        GarminState {
            connected_at: now_ms,
            pull_from: now_ms - FIRST_PULL_DAYS * DAY_MS,
            newest_pulled: None,
            last_sync_at: None,
            last_result: None,
            auth_expired: false,
            last_weight_at: None,
            readiness: None,
            push_calendar: true,
            history: None,
            gear_applied: None,
        }
    }

    /// Take what a run changed, keeping this state's options (they may have been changed
    /// while the run went on).
    fn absorb_run(&mut self, run: GarminState) {
        self.newest_pulled = run.newest_pulled;
        self.last_sync_at = run.last_sync_at;
        self.last_result = run.last_result;
        self.auth_expired = run.auth_expired;
        self.last_weight_at = run.last_weight_at;
        self.readiness = run.readiness;
        self.history = run.history;
        self.gear_applied = run.gear_applied;
    }
}

fn session_path(db: &Db) -> PathBuf {
    db.dir().join("garmin-session.json")
}

fn state_path(db: &Db) -> PathBuf {
    db.dir().join("garmin-state.json")
}

fn load(db: &Db) -> Option<Session> {
    serde_json::from_slice(&std::fs::read(session_path(db)).ok()?).ok()
}

fn save(db: &Db, s: &Session) -> Result<()> {
    let path = session_path(db);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn load_state(db: &Db) -> Option<GarminState> {
    serde_json::from_slice(&std::fs::read(state_path(db)).ok()?).ok()
}

fn save_state(db: &Db, s: &GarminState) -> Result<()> {
    storage::write_atomic(&state_path(db), &serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?)
}

/// The state file, created when a session exists without one (signed in before it existed).
fn state_or_init(db: &Db, now_ms: i64) -> Option<GarminState> {
    load(db)?;
    if let Some(s) = load_state(db) {
        return Some(s);
    }
    let s = GarminState::new(now_ms);
    if let Err(e) = save_state(db, &s) {
        log::warn!("cannot write garmin-state.json: {e}");
    }
    Some(s)
}

/// Write a run's state, unless the rider disconnected meanwhile.
fn store_run(db: &Db, run: GarminState) {
    if load(db).is_none() {
        return;
    }
    let mut disk = load_state(db).unwrap_or_else(|| run.clone());
    disk.absorb_run(run);
    if let Err(e) = save_state(db, &disk) {
        log::warn!("cannot write garmin-state.json: {e}");
    }
}

/// Managed state: one sync at a time.
#[derive(Default)]
pub struct GarminSync {
    lock: tokio::sync::Mutex<()>,
    running: AtomicBool,
    /// The full history import is going on (it holds `lock`).
    importing: AtomicBool,
}

// ---------------------------------------------------------------------------
// Status and sign-in

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminStatus {
    pub connected: bool,
    pub display_name: Option<String>,
    pub auth_expired: bool,
    pub connected_at: Option<i64>,
    pub last_sync_at: Option<i64>,
    pub last_result: Option<SyncReport>,
    pub push_calendar: bool,
    pub syncing: bool,
    /// The last full history import.
    pub history: Option<HistoryState>,
    pub history_running: bool,
    /// Another device runs Garmin sync (D-45); `null` when this one does or when not connected.
    pub other_device: Option<String>,
}

fn status(db: &Db, sync: &GarminSync) -> GarminStatus {
    let session = load(db);
    let connected = session.is_some();
    let state = state_or_init(db, storage::now_ms());
    GarminStatus {
        connected,
        display_name: session.and_then(|s| s.display_name),
        auth_expired: state.as_ref().is_some_and(|s| s.auth_expired),
        connected_at: state.as_ref().map(|s| s.connected_at),
        last_sync_at: state.as_ref().and_then(|s| s.last_sync_at),
        last_result: state.as_ref().and_then(|s| s.last_result.clone()),
        push_calendar: state.as_ref().is_none_or(|s| s.push_calendar),
        syncing: sync.running.load(Ordering::SeqCst),
        history: state.as_ref().and_then(|s| s.history.clone()),
        history_running: sync.importing.load(Ordering::SeqCst),
        other_device: if connected { other_device(db) } else { None },
    }
}

/// After a sign-in: create the state file on the first connection, else keep it and
/// clear `authExpired` (reconnecting the same account carries on).
fn connected(db: &Db, now_ms: i64) -> Result<()> {
    let state = match load_state(db) {
        Some(s) => GarminState { auth_expired: false, ..s },
        None => GarminState::new(now_ms),
    };
    save_state(db, &state)
}

async fn finish_login(db: &Db, sync: &GarminSync, ticket: &str) -> Result<GarminStatus> {
    LOGIN_GEN.fetch_add(1, Ordering::SeqCst);
    let now = storage::now_ms();
    let session = garmin::login_with_ticket(ticket, now / 1000).await.map_err(|e| e.to_string())?;
    let mut c = Client::new(session);
    let name = c.display_name().await.ok();
    c.session.display_name = name;
    save(db, &c.session)?;
    connected(db, now)?;
    take_ownership(db, now)?;
    Ok(status(db, sync))
}

#[tauri::command]
pub async fn garmin_status(app: AppHandle) -> Result<GarminStatus> {
    let handle = app.clone();
    blocking(app, move |db| {
        let sync = handle.state::<GarminSync>();
        Ok(status(db, &sync))
    })
    .await
}

/// Forget the tokens and this device's sync state (garminIds and links stay).
#[tauri::command]
pub fn garmin_disconnect(db: State<'_, Db>, sync: State<'_, GarminSync>) -> GarminStatus {
    let _ = std::fs::remove_file(session_path(&db));
    let _ = std::fs::remove_file(state_path(&db));
    status(&db, &sync)
}

/// Finish a sign-in with the ticket the app found in its own URL (in-app flow).
#[tauri::command]
pub async fn garmin_login_ticket(db: State<'_, Db>, sync: State<'_, GarminSync>, ticket: String) -> Result<GarminStatus> {
    finish_login(&db, &sync, &ticket).await
}

/// Desktop: sign in in a separate window (zwo-trainer's flow). The ticket script sends the
/// window to a sentinel URL, which `on_navigation` intercepts.
#[tauri::command]
pub async fn garmin_connect_window(app: AppHandle, db: State<'_, Db>, sync: State<'_, GarminSync>) -> Result<GarminStatus> {
    #[cfg(desktop)]
    {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        use tauri::Manager;
        if let Some(w) = app.get_webview_window("garmin-login") {
            let _ = w.close();
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<Option<String>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let tx_nav = tx.clone();
        let url: tauri::Url = garmin::signin_url().parse().map_err(|e| format!("{e:?}"))?;
        let win = tauri::WebviewWindowBuilder::new(&app, "garmin-login", tauri::WebviewUrl::External(url))
            .title("Sign in to Garmin Connect")
            .inner_size(480.0, 720.0)
            .initialization_script(garmin::ticket_script("https://biketo.invalid/garmin-ticket"))
            .on_navigation(move |u| {
                if u.host_str() == Some("biketo.invalid") {
                    if let (Some(t), Some(s)) = (garmin::ticket_from_url(u.as_str()), tx_nav.lock().unwrap().take()) {
                        let _ = s.send(Some(t));
                    }
                    return false;
                }
                true
            })
            .build()
            .map_err(|e| e.to_string())?;
        let tx_close = tx.clone();
        win.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Destroyed)
                && let Some(s) = tx_close.lock().unwrap().take()
            {
                let _ = s.send(None);
            }
        });
        let ticket = tokio::time::timeout(Duration::from_secs(600), rx)
            .await
            .map_err(|_| "Garmin sign-in timed out".to_string())?
            .map_err(|e| e.to_string())?;
        let _ = win.close();
        let ticket = ticket.ok_or("Garmin sign-in was cancelled")?;
        finish_login(&db, &sync, &ticket).await
    }
    #[cfg(mobile)]
    {
        let _ = (app, db, sync);
        Err("A separate sign-in window is not available on this device; use the in-app sign-in".into())
    }
}

/// In-app sign-in (Android, also usable on desktop): the main view goes to Garmin's page; the
/// ticket script, re-injected every second while it runs, brings the app back with
/// `?garminTicket=ST-…`, and the frontend calls `garmin_login_ticket`. Android's back button
/// returns to the app without signing in.
#[tauri::command]
pub fn garmin_connect_inline(window: tauri::WebviewWindow) -> Result<()> {
    let mut back = window.url().map_err(|e| e.to_string())?;
    back.set_query(None);
    back.set_fragment(None);
    let script = garmin::ticket_script(back.as_str());
    let url: tauri::Url = garmin::signin_url().parse().map_err(|e| format!("{e:?}"))?;
    let attempt = LOGIN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    window.navigate(url).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn(async move {
        for _ in 0..600 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if LOGIN_GEN.load(Ordering::SeqCst) != attempt {
                break;
            }
            let _ = window.eval(&script);
        }
    });
    Ok(())
}

/// "Send planned sessions" (Settings). A missing value keeps the current one.
#[tauri::command]
pub fn garmin_options_set(
    db: State<'_, Db>,
    sync: State<'_, GarminSync>,
    push_calendar: Option<bool>,
) -> Result<GarminStatus> {
    let mut s = state_or_init(&db, storage::now_ms()).ok_or("Garmin is not connected")?;
    s.push_calendar = push_calendar.unwrap_or(s.push_calendar);
    save_state(&db, &s)?;
    Ok(status(&db, &sync))
}

/// The cached readiness of `day` (fetched by the last sync).
#[tauri::command]
pub async fn garmin_readiness(app: AppHandle, day: String) -> Result<Option<Readiness>> {
    blocking(app, move |db| {
        let state = load(db).and_then(|_| load_state(db));
        Ok(state.and_then(|s| s.readiness).filter(|r| r.day == day))
    })
    .await
}

// ---------------------------------------------------------------------------
// The sync run

/// Why a step stopped: an auth error ends the run, anything else is reported.
#[derive(Debug)]
enum Stop {
    Auth(String),
    Other(String),
}

impl From<garmin::Error> for Stop {
    fn from(e: garmin::Error) -> Self {
        if e.is_auth() { Stop::Auth(e.to_string()) } else { Stop::Other(e.to_string()) }
    }
}

impl From<String> for Stop {
    fn from(e: String) -> Self {
        Stop::Other(e)
    }
}

/// Report a per-item problem and go on, unless it is an auth error.
fn note(report: &mut SyncReport, step: &str, e: impl Into<Stop>) -> std::result::Result<(), Stop> {
    match e.into() {
        Stop::Other(m) => {
            report.errors.push(format!("{step}: {m}"));
            Ok(())
        }
        auth => Err(auth),
    }
}

fn stamp(now_ms: i64, prev: i64) -> i64 {
    now_ms.max(prev + 1)
}

fn day_of(ms: i64, tz: i32) -> String {
    Day::of_ms(ms, tz).to_string()
}

/// Change a stored activity (it must still exist).
fn edit_activity(db: &Db, id: &str, now_ms: i64, f: impl FnOnce(&mut Activity) -> Result<()>) -> Result<Activity> {
    let conn = db.conn();
    let mut a = storage::get::<Activity>(&conn, id)?.filter(|a| !a.deleted).ok_or("Activity not found")?;
    f(&mut a)?;
    a.updated_at = stamp(now_ms, a.updated_at);
    storage::put(&conn, &a)?;
    Ok(a)
}

/// Run the steps. Never fails: problems go
/// into the report; an auth error stops the run and sets `authExpired`.
pub async fn run<S: GarminSource>(src: &mut S, db: &Db, rides: &Rides, st: &mut GarminState, now_ms: i64, tz: i32) -> SyncReport {
    let mut report = SyncReport { at: now_ms, ..Default::default() };
    let mut auth = None;
    let steps: [(&str, bool); 6] = [
        ("Pull", true),
        ("Bikes", true),
        ("Weight", true),
        ("Thresholds", true),
        ("Calendar", st.push_calendar),
        ("Readiness", true),
    ];
    for (name, on) in steps {
        if !on {
            continue;
        }
        let r = match name {
            "Pull" => pull(src, db, st, &mut report, now_ms, tz).await,
            "Bikes" => gear(src, db, st, &mut report, now_ms).await,
            "Weight" => weight(src, db, rides, st, &mut report, now_ms, tz).await,
            "Thresholds" => thresholds(src, db, rides, &mut report, now_ms, tz).await,
            "Calendar" => calendar(src, db, rides, &mut report, now_ms, tz).await,
            _ => readiness(src, st, now_ms, tz).await,
        };
        match r {
            Ok(()) => {}
            Err(Stop::Other(m)) => report.errors.push(format!("{name}: {m}")),
            Err(Stop::Auth(m)) => {
                auth = Some(m);
                break;
            }
        }
    }
    st.auth_expired = auth.is_some();
    if let Some(m) = auth {
        report.errors.push(m);
    }
    st.last_sync_at = Some(now_ms);
    st.last_result = Some(report.clone());
    report
}

/// Garmin's activities, newest first: pages until a short one, one reaching back before
/// `stop_before`, or `max_pages`. `on_page` gets the count so far.
async fn list_remote<S: GarminSource>(
    src: &mut S,
    max_pages: u32,
    stop_before: i64,
    mut on_page: impl FnMut(u32),
) -> std::result::Result<Vec<RemoteActivity>, garmin::Error> {
    let mut remote: Vec<RemoteActivity> = vec![];
    let mut seen = std::collections::HashSet::new();
    for page in 0..max_pages {
        let list = src.activities(page * PAGE, PAGE).await?;
        let (full, older, before) = (list.len() >= PAGE as usize, list.iter().any(|r| r.start_ms < stop_before), seen.len());
        // an activity recorded meanwhile shifts the pages: the same one can come twice
        remote.extend(list.into_iter().filter(|r| seen.insert(r.id)));
        on_page(remote.len() as u32);
        if older || !full || seen.len() == before {
            break;
        }
    }
    Ok(remote)
}

/// Link `remote` to the local activities it matches and fill their RPE; returns the
/// activities to import, in `remote` order.
fn link_known(db: &Db, remote: &[RemoteActivity], report: &mut SyncReport, now_ms: i64) -> std::result::Result<Vec<RemoteActivity>, Stop> {
    let local = storage::list_all::<Activity>(&db.conn())?;
    let mut imports = vec![];
    for action in plan_pull(&local, remote) {
        let r = match action {
            PullAction::Link { activity_id, garmin_id } => edit_activity(db, &activity_id, now_ms, |a| {
                a.garmin_id = Some(garmin_id);
                Ok(())
            })
            .map(|_| report.linked += 1),
            PullAction::SetRpe { activity_id, rpe } => {
                edit_activity(db, &activity_id, now_ms, |a| a.set_rpe(Some(rpe), now_ms).map_err(|e| e.to_string())).map(|_| report.rpe_set += 1)
            }
            PullAction::Import(r) => {
                imports.push(r);
                Ok(())
            }
        };
        if let Err(e) = r {
            note(report, "Pull", e)?;
        }
    }
    Ok(imports)
}

fn import_meta(r: &RemoteActivity) -> ImportMeta {
    ImportMeta { source: Source::Garmin, garmin_id: Some(r.id), name: Some(r.name.clone()), rpe: r.rpe }
}

/// "Morning ride (2026-11-20)", for messages.
fn label(r: &RemoteActivity, tz: i32) -> String {
    format!("{} ({})", if r.name.is_empty() { &r.type_key } else { &r.name }, day_of(r.start_ms, tz))
}

/// Garmin is refusing or failing every request.
fn limited() -> Stop {
    Stop::Other("Garmin is limiting requests. Press Import again later to continue.".into())
}

/// The full history import (D-42): everything older than the regular pull, oldest first,
/// with a pause of `gap` between downloads. What is already stored is not downloaded
/// again, so a run that stopped resumes where it was; the state file follows along, as the
/// app can be closed at any time. `interrupted` is asked before each download and gives
/// the reason to stop. Rate limiting (429), a lost network, an expired sign-in and a file
/// that can't be stored stop it at once, as do two refusals or server errors in a row. An
/// activity without a readable FIT file, or that fails alone, is counted and passed over,
/// so it can't block the rest for good.
#[allow(clippy::too_many_arguments)]
async fn pull_history<S: GarminSource>(
    src: &mut S,
    db: &Db,
    st: &mut GarminState,
    report: &mut SyncReport,
    now_ms: i64,
    tz: i32,
    gap: std::time::Duration,
    interrupted: impl Fn() -> Option<String>,
    mut on_progress: impl FnMut(HistoryProgress),
) -> std::result::Result<(), Stop> {
    let mut progress = HistoryProgress::default();
    // an unfinished import goes on counting
    let mut h = match st.history.take() {
        Some(h) if h.finished_at.is_none() => h,
        _ => HistoryState { started_at: now_ms, ..Default::default() },
    };
    (h.skipped, h.failed) = (0, 0); // tried again
    st.history = Some(h.clone());
    st.gear_applied = None; // the old rides get their bikes too, now or at the next sync
    store_run(db, st.clone());

    // 404: that activity has no file; anything else may be Garmin refusing every request
    let trouble = |e: &garmin::Error| matches!(e, garmin::Error::Http { status, .. } if *status != 404);
    let refused = |e: &garmin::Error| matches!(e, garmin::Error::Http { status: 429, .. });
    let listed = list_remote(src, u32::MAX, i64::MIN, |n| {
        progress.listed = n;
        on_progress(progress);
    })
    .await;
    let mut remote = listed.map_err(|e| if trouble(&e) { limited() } else { e.into() })?;
    remote.retain(|r| r.start_ms < st.pull_from);
    let imports = link_known(db, &remote, report, now_ms)?;
    progress.total = imports.len() as u32;
    on_progress(progress);

    let mut troubles = 0;
    for (i, r) in imports.iter().rev().enumerate() {
        if i > 0 {
            tokio::time::sleep(gap).await;
        }
        if let Some(why) = interrupted() {
            return Err(Stop::Other(why));
        }
        match src.fit(r.id).await {
            Ok(bytes) => {
                troubles = 0;
                // told apart from a storage problem, which would fail every activity
                if let Err(e) = velo_core::analytics::fit_import::decode(&bytes) {
                    log::warn!("Garmin history: {}: {e}", label(r, tz));
                    h.failed += 1;
                } else if analytics::import_one(db, &bytes, import_meta(r), now_ms)?.is_some() {
                    h.imported += 1;
                } else {
                    h.skipped += 1;
                }
            }
            Err(e) if refused(&e) || (trouble(&e) && troubles > 0) => return Err(limited()),
            Err(e @ (garmin::Error::Http { .. } | garmin::Error::NoFit(_))) => {
                troubles = u32::from(trouble(&e));
                log::warn!("Garmin history: {}: {e}", label(r, tz));
                h.failed += 1;
            }
            Err(e) => return Err(e.into()),
        }
        st.history = Some(h.clone());
        store_run(db, st.clone());
        progress.done = i as u32 + 1;
        on_progress(progress);
    }
    h.finished_at = Some(now_ms);
    st.history = Some(h);
    match gear(src, db, st, report, now_ms).await {
        Err(Stop::Other(m)) => report.errors.push(format!("Bikes: {m}")), // the next sync does it
        other => return other,
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Garmin gear (D-60)

/// Activities per request of a bike's list.
const GEAR_PAGE: u32 = 100;

/// Garmin gear uuid → BikeTo bike.
pub type GearMap = std::collections::BTreeMap<String, String>;

/// The matching the rider made, kept on the bikes.
fn gear_map(db: &Db) -> Result<GearMap> {
    let mut bikes = storage::list::<Bike>(&db.conn())?;
    // two devices may have matched the same one: the last change wins
    bikes.sort_by_key(|b| b.updated_at);
    Ok(bikes.into_iter().flat_map(|b| b.garmin_gear.into_iter().map(move |u| (u, b.id.clone()))).collect())
}

/// Match a Garmin bike to a BikeTo bike, or to none.
fn set_gear(db: &Db, uuid: &str, bike_id: Option<&str>, now_ms: i64) -> Result<()> {
    let conn = db.conn();
    let bikes = storage::list::<Bike>(&conn)?;
    if bike_id.is_some_and(|id| !bikes.iter().any(|b| b.id == id)) {
        return Err("Bike not found".into());
    }
    for mut b in bikes {
        let (has, wants) = (b.garmin_gear.iter().any(|u| u == uuid), bike_id == Some(b.id.as_str()));
        if has == wants {
            continue;
        }
        if wants {
            b.garmin_gear.push(uuid.to_string());
        } else {
            b.garmin_gear.retain(|u| u != uuid);
        }
        b.updated_at = stamp(now_ms, b.updated_at);
        storage::put(&conn, &b)?;
    }
    Ok(())
}

/// Give each ride the bike of its Garmin gear. Every ride when the matching changed since
/// the last time (or after a history import), else each bike's newest page. A ride is only
/// touched when its gear leads to another bike than the last time, so a bike the rider
/// picked in BikeTo stays.
async fn gear<S: GarminSource>(
    src: &mut S,
    db: &Db,
    st: &mut GarminState,
    report: &mut SyncReport,
    now_ms: i64,
) -> std::result::Result<(), Stop> {
    let map = gear_map(db)?;
    let mut all = st.gear_applied.as_ref() != Some(&map);
    let bikes: std::collections::HashMap<String, String> = storage::list::<Bike>(&db.conn())?.into_iter().map(|b| (b.id, b.name)).collect();
    let rides = storage::list::<Activity>(&db.conn())?;
    let rides = || rides.iter().filter(|a| a.sport.is_cycling()).filter_map(|a| a.garmin_id.map(|id| (a, id)));
    let mut failed = false;
    // a ride can have several matched bikes on Garmin
    let bikes_of = loop {
        let mut bikes_of = std::collections::HashMap::<i64, Vec<&String>>::new();
        for (uuid, bike) in &map {
            match gear_ids(src, uuid, all).await {
                Ok(ids) => ids.into_iter().for_each(|id| bikes_of.entry(id).or_default().push(bike)),
                Err(e) => {
                    failed = true;
                    let name = bikes.get(bike).map_or("bike", |n| n.as_str());
                    note(report, "Bikes", Stop::from(e).prefixed(name))?;
                }
            }
        }
        // Another bike than the last time: changed on Garmin, or the ride has two and the
        // newest pages only show one of them. The full lists tell.
        let moved = rides().any(|(a, id)| a.garmin_bike.as_ref().is_some_and(|b| bikes_of.get(&id).is_some_and(|l| !l.contains(&b))));
        if all || failed || !moved {
            break bikes_of;
        }
        all = true;
    };
    for (a, id) in rides() {
        let Some(list) = bikes_of.get(&id) else { continue };
        if a.garmin_bike.as_ref().is_some_and(|b| list.contains(&b)) {
            continue;
        }
        // a failed list may hold the bike this ride already has
        if failed && a.garmin_bike.is_some() {
            continue;
        }
        let bike = list[0];
        let r = edit_activity(db, &a.id, now_ms, |a| {
            a.bike_id = Some(bike.clone());
            a.garmin_bike = Some(bike.clone());
            Ok(())
        });
        match r {
            Ok(_) => report.bikes_set += u32::from(a.bike_id.as_ref() != Some(bike)),
            Err(e) => note(report, "Bikes", e)?,
        }
    }
    if map.is_empty() || (!failed && !bikes_of.is_empty()) {
        st.gear_applied = Some(map);
    }
    Ok(())
}

/// The activities done with a Garmin bike: all of them, or the newest page.
async fn gear_ids<S: GarminSource>(src: &mut S, uuid: &str, all: bool) -> std::result::Result<std::collections::HashSet<i64>, garmin::Error> {
    let mut seen = std::collections::HashSet::new();
    loop {
        let ids = match src.gear_activities(uuid, seen.len() as u32, GEAR_PAGE).await {
            // deleted from Garmin
            Err(garmin::Error::Http { status: 404, .. }) => {
                log::warn!("Garmin gear {uuid}: not found");
                return Ok(seen);
            }
            r => r?,
        };
        let before = seen.len();
        seen.extend(ids);
        if !all || seen.len() == before {
            return Ok(seen);
        }
    }
}

/// A bike of the rider's Garmin gear, with the BikeTo bike it is matched to.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GearRow {
    #[serde(flatten)]
    pub gear: RemoteGear,
    pub bike_id: Option<String>,
}

/// Garmin's bikes with their match; a matched one Garmin no longer lists comes last, so it
/// can be unmatched.
fn gear_rows(list: Vec<RemoteGear>, map: &GearMap) -> Vec<GearRow> {
    let gone: Vec<RemoteGear> = map
        .keys()
        .filter(|u| !list.iter().any(|g| &g.uuid == *u))
        .map(|u| RemoteGear { uuid: u.clone(), name: "No longer in Garmin".into(), retired: true })
        .collect();
    list.into_iter().chain(gone).map(|gear| GearRow { bike_id: map.get(&gear.uuid).cloned(), gear }).collect()
}

/// The rider's Garmin bikes (asks Garmin).
#[tauri::command]
pub async fn garmin_gear_list(db: State<'_, Db>) -> Result<Vec<GearRow>> {
    let mut client = Client::new(load(&db).ok_or("Garmin is not connected")?);
    let list = client.gear().await;
    if client.session_changed() && load(&db).is_some() {
        let _ = save(&db, &client.session);
    }
    Ok(gear_rows(list.map_err(|e| e.to_string())?, &gear_map(&db)?))
}

/// Match a Garmin bike to a BikeTo bike (`None` = to none); the next sync sets the rides.
#[tauri::command]
pub async fn garmin_gear_set(app: AppHandle, uuid: String, bike_id: Option<String>) -> Result<()> {
    blocking(app, move |db| set_gear(db, &uuid, bike_id.as_deref(), storage::now_ms())).await
}

/// The watch's heart rate for the linked rides BikeTo recorded without a strap: written into
/// their FIT file, so the chart, the analysis and the export have it. Each ride is asked for
/// once; a failed download is tried again at the next sync.
async fn watch_heart_rate<S: GarminSource>(src: &mut S, db: &Db, report: &mut SyncReport, now_ms: i64, tz: i32) -> std::result::Result<(), Stop> {
    let rides: Vec<Activity> = storage::list::<Activity>(&db.conn())?
        .into_iter()
        .filter(|a| a.source == Source::App && a.avg_hr_bpm.is_none() && a.watch_hr.is_none())
        .collect();
    for a in rides {
        let Some(garmin_id) = a.garmin_id else { continue };
        // not here yet: the file comes with a WebDAV sync
        if !storage::fit_path(db.dir(), &a.id).exists() {
            continue;
        }
        let what = format!("{} ({}), heart rate", a.name, day_of(a.start_time, tz));
        let filled = match src.fit(garmin_id).await {
            Ok(watch) => fill_heart_rate(db, &a, &watch, now_ms, tz),
            Err(garmin::Error::NoFit(_) | garmin::Error::Http { status: 404, .. }) => no_heart_rate(db, &a.id, now_ms),
            Err(e) => {
                note(report, "Pull", Stop::from(e).prefixed(&what))?;
                continue;
            }
        };
        if let Err(e) = filled {
            note(report, "Pull", format!("{what}: {e}"))?;
        }
    }
    Ok(())
}

fn no_heart_rate(db: &Db, id: &str, now_ms: i64) -> Result<()> {
    edit_activity(db, id, now_ms, |a| {
        a.watch_hr = Some(false);
        Ok(())
    })
    .map(|_| ())
}

fn fill_heart_rate(db: &Db, a: &Activity, watch: &[u8], now_ms: i64, tz: i32) -> Result<()> {
    use velo_core::analytics::{fit_import, watch_hr};
    let path = storage::fit_path(db.dir(), &a.id);
    let ours = std::fs::read(&path).map_err(|e| format!("cannot read the FIT file: {e}"))?;
    let decoded = fit_import::decode(&ours).map_err(|e| e.to_string())?;
    let filled = fit_import::track(watch)
        .ok()
        .and_then(|w| watch_hr::heart_rate(&decoded.samples, a.start_time.div_euclid(1000), a.duration_s.saturating_sub(a.moving_s), &w))
        .and_then(|hr| velo_core::fit::fill_heart_rate(&ours, &hr));
    let Some(filled) = filled else { return no_heart_rate(db, &a.id, now_ms) };
    let decoded = fit_import::decode(&filled).map_err(|e| e.to_string())?;
    let (ftp, hr) = crate::thresholds::snapshot(&db.conn()).for_activity(a, tz);
    storage::mark_fit_changed(db.dir(), &a.id)?;
    storage::write_atomic(&path, &filled)?;
    edit_activity(db, &a.id, now_ms, |a| {
        a.set_heart_rate(&decoded.samples);
        a.reanalyze(&decoded.samples, ftp, hr);
        a.set_file_values(&decoded);
        a.watch_hr = Some(true);
        Ok(())
    })
    .map(|_| ())
}

/// Pull: list back to the cut-off, plan, link / fill RPE / import, then the watch's
/// heart rate for linked rides.
async fn pull<S: GarminSource>(
    src: &mut S,
    db: &Db,
    st: &mut GarminState,
    report: &mut SyncReport,
    now_ms: i64,
    tz: i32,
) -> std::result::Result<(), Stop> {
    let cutoff = st.newest_pulled.map(|n| n - REPULL_DAYS * DAY_MS).unwrap_or(st.pull_from);
    let mut remote = list_remote(src, MAX_PAGES, cutoff, |_| {}).await?;
    remote.retain(|r| r.start_ms >= cutoff);
    let imports = link_known(db, &remote, report, now_ms)?;
    // oldest first
    let mut fetch_failed = false;
    for r in imports.into_iter().rev() {
        let what = label(&r, tz);
        let bytes = match src.fit(r.id).await {
            Ok(b) => b,
            Err(e) => {
                fetch_failed = true;
                note(report, "Pull", Stop::from(e).prefixed(&what))?;
                continue;
            }
        };
        match analytics::import_one(db, &bytes, import_meta(&r), now_ms) {
            Ok(Some(_)) => report.imported += 1,
            Ok(None) => log::info!("Garmin activity {} is a duplicate of a stored one, skipped", r.id),
            Err(e) => note(report, "Pull", format!("{what}: {e}"))?,
        }
    }
    // A failed download is retried next time: the window only moves on when all came in.
    if !fetch_failed && let Some(newest) = remote.iter().map(|r| r.start_ms).max() {
        st.newest_pulled = Some(st.newest_pulled.map_or(newest, |n| n.max(newest)));
    }
    watch_heart_rate(src, db, report, now_ms, tz).await
}

impl Stop {
    fn prefixed(self, what: &str) -> Stop {
        match self {
            Stop::Other(m) => Stop::Other(format!("{what}: {m}")),
            auth => auth,
        }
    }
}

/// Store the newest weigh-in as the rider weight (same path as `rider_set`, so the ride
/// engine gets it). Returns the weight when it changed.
fn apply_weight(db: &Db, rides: &Rides, kg: f64, now_ms: i64) -> Result<Option<f64>> {
    let conn = db.conn();
    let current = storage::rider_settings(&conn)?;
    if current.is_some_and(|r| (r.weight_kg - kg).abs() < 0.05) {
        return Ok(None);
    }
    let input = match current {
        Some(r) => RiderInput { weight_kg: kg, ..RiderInput::of(&r) },
        None => RiderInput { ftp_w: rides.ftp_w(), weight_kg: kg, max_hr: None, resting_hr: None, birth_year: None, lthr_bpm: None },
    };
    settings::set_rider(&conn, rides, input, now_ms)?;
    Ok(Some(kg))
}

/// 2. Weight: the newest weigh-in of the last 30 days, when newer than the last applied.
async fn weight<S: GarminSource>(
    src: &mut S,
    db: &Db,
    rides: &Rides,
    st: &mut GarminState,
    report: &mut SyncReport,
    now_ms: i64,
    tz: i32,
) -> std::result::Result<(), Stop> {
    let today = Day::of_ms(now_ms, tz);
    let list = src.weights(&today.shift(-WEIGHT_DAYS).to_string(), &today.to_string()).await?;
    let Some(w) = list.into_iter().max_by_key(|w| w.at_ms) else { return Ok(()) };
    if st.last_weight_at.is_some_and(|t| w.at_ms <= t) {
        return Ok(());
    }
    report.weight_kg = apply_weight(db, rides, w.kg, now_ms)?;
    st.last_weight_at = Some(w.at_ms);
    Ok(())
}

/// The answers' structure (key names, never values) is logged once per launch: the
/// endpoints are unverified.
static THRESHOLDS_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Why a Garmin value cannot be taken without breaking the HR cross-checks (max above
/// resting and above LTHR, LTHR above resting), given today's values.
fn hr_conflict(metric: Metric, value: f64, max: Option<u16>, lthr: Option<u16>, resting: Option<u16>) -> Option<&'static str> {
    let v = value.round();
    match metric {
        Metric::MaxHr if resting.is_some_and(|r| v <= f64::from(r)) => Some("not above the resting HR"),
        Metric::MaxHr if lthr.is_some_and(|l| v <= f64::from(l)) => Some("not above the threshold HR"),
        Metric::Lthr if max.is_some_and(|m| v >= f64::from(m)) => Some("not below the max HR"),
        Metric::Lthr if resting.is_some_and(|r| v <= f64::from(r)) => Some("not above the resting HR"),
        _ => None,
    }
}

/// Thresholds step (D-51): FTP, LTHR and max HR. Garmin wins over its own older values: a
/// sane value that differs from today's becomes a dated `garmin` history entry (Garmin's
/// date for the FTP when it gives one, else today). It never replaces a manual entry of
/// the same day, and a heart rate that would break the cross-checks is skipped (both
/// logged). The activities to re-analyse go to `report.impacted`; the caller does it in the
/// background. A failure other than auth is logged and never fails the run.
async fn thresholds<S: GarminSource>(src: &mut S, db: &Db, rides: &Rides, report: &mut SyncReport, now_ms: i64, tz: i32) -> std::result::Result<(), Stop> {
    let t = match src.thresholds().await {
        Ok(t) => t,
        Err(e) if e.is_auth() => return Err(e.into()),
        Err(e) => {
            log::warn!("garmin thresholds: {e}");
            return Ok(());
        }
    };
    if !THRESHOLDS_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        for line in &t.raw {
            log::info!("garmin thresholds, shape of {line}");
        }
        log::info!("garmin thresholds, parsed: ftp {:?} W (day {:?}), lthr {:?} bpm, max hr {:?} bpm", t.ftp_w, t.ftp_day, t.lthr_bpm, t.max_hr);
    }
    let today = Day::of_ms(now_ms, tz);
    let ranged = |m: Metric, v: f64| (m.range().0..=m.range().1).contains(&v).then_some(v);
    let found = [
        (Metric::Ftp, t.ftp_w.and_then(|f| ranged(Metric::Ftp, f)), t.ftp_day.as_deref().and_then(Day::parse)),
        (Metric::MaxHr, t.max_hr.and_then(|h| ranged(Metric::MaxHr, f64::from(h))), None),
        (Metric::Lthr, t.lthr_bpm.and_then(|h| ranged(Metric::Lthr, f64::from(h))), None),
    ];
    for (metric, value, day) in found {
        let Some(value) = value else { continue };
        let line = {
            let conn = db.conn();
            let th = crate::thresholds::snapshot(&conn);
            let now_value = match metric {
                Metric::Ftp => th.ftp_at(today),
                Metric::MaxHr => th.max_hr_at(today).map(f64::from),
                Metric::Lthr => th.lthr_at(today).map(f64::from),
            };
            if now_value.is_some_and(|v| (v - value.round()).abs() < 0.5) {
                continue;
            }
            if let Some(why) = hr_conflict(metric, value, th.max_hr_at(today), th.lthr_at(today), th.resting_hr) {
                log::warn!("garmin thresholds: {} {} skipped, {why}", metric.label(), value.round());
                continue;
            }
            // Garmin's date, unless a newer entry would hide it: Garmin wins, so then it is dated today
            let mut from = day.filter(|d| *d <= today).unwrap_or(today);
            if th.entries.iter().any(|e| !e.deleted && e.metric == metric && e.from > from) {
                from = today;
            }
            if th.entries.iter().any(|e| !e.deleted && e.metric == metric && e.from == from && e.source != ThresholdSource::Garmin) {
                log::info!("garmin thresholds: {} {} skipped, a manual entry exists for {from}", metric.label(), value.round());
                continue;
            }
            (from, match metric {
                Metric::Ftp => format!("FTP {} W from Garmin", value.round()),
                Metric::MaxHr => format!("Max HR {} bpm from Garmin", value.round()),
                Metric::Lthr => format!("LTHR {} bpm from Garmin", value.round()),
            })
        };
        match crate::thresholds::save_entry(db, rides, crate::thresholds::EntryInput::new(metric, value, line.0, ThresholdSource::Garmin), now_ms, tz) {
            Ok((_, ids)) => {
                report.impacted.extend(ids);
                report.thresholds.push(line.1);
            }
            Err(e) => log::warn!("garmin thresholds: {e}"),
        }
    }
    Ok(())
}

fn role_label(r: Role) -> &'static str {
    match r {
        Role::Key => "Key",
        Role::Long => "Long",
        Role::Easy => "Easy",
        Role::Recovery => "Recovery",
        Role::Test => "Test",
        Role::Event => "Event",
        Role::Strength => "Strength",
    }
}

/// The Garmin body of a planned session at `ftp_w`.
fn session_body(conn: &rusqlite::Connection, s: &PlannedSession, ftp_w: f64) -> serde_json::Value {
    let load = if s.is_strength() { String::new() } else { format!(" · {:.0} TSS", s.target_tss) };
    let description = format!("BikeTo · {}{load}. {BIKETO_MARK}: changes made in Garmin Connect are overwritten.", role_label(s.role));
    let open = || open_workout(s.duration_min * 60, &s.title, &description);
    // Every session goes as its Garmin form, ±5 % FTP (D-42, D-46).
    let send = |w: &velo_core::workout::Workout| workout_to_garmin(&garmin_form(w), ftp_w, &s.title, &description, HALF_RANGE);
    match &s.kind {
        SessionKind::Workout { .. } => s.workout.as_ref().map(send).unwrap_or_else(open),
        SessionKind::FtpTest => send(&s.workout.clone().unwrap_or_else(velo_core::plan::ramp_test)),
        SessionKind::Library { workout_id } => match crate::library::get_live(conn, workout_id) {
            Ok(w) => send(&w.workout),
            Err(_) => open(),
        },
        SessionKind::Strength { exercises, .. } => garmin::strength_to_garmin(exercises, s.duration_min * 60, &s.title, &description),
        // Events (and group rides, which are filtered out of the push): one open step.
        SessionKind::Event | SessionKind::GroupRide { .. } => open(),
    }
}

/// The sessions that should be on the Garmin calendar, and the stored links.
fn calendar_plan(db: &Db, rides: &Rides, today: Day, tz: i32) -> Result<(Vec<Desired>, Vec<GarminLink>)> {
    let conn = db.conn();
    let sessions = crate::plan::sessions_between(&conn, today, today.shift(CALENDAR_DAYS - 1))?;
    let acts = storage::list::<Activity>(&conn)?;
    let library = crate::plan::library_workouts(&conn, &sessions);
    let states = velo_core::plan::session_states(&sessions, &acts, &library, tz, today);
    let ftp_w = storage::rider_settings(&conn)?.map(|r| r.ftp_w).unwrap_or_else(|| rides.ftp_w());
    let desired = sessions
        .iter()
        .zip(&states)
        // missed: today's, the day ridden without it (the plan makes it up on another day)
        .filter(|(s, st)| {
            !s.deleted
                && !s.skipped
                && !matches!(st.status, SessionStatus::Done | SessionStatus::Missed)
                && !matches!(s.kind, SessionKind::Event | SessionKind::GroupRide { .. })
        })
        .map(|(s, _)| {
            let body = session_body(&conn, s, ftp_w);
            Desired { session_id: s.id.clone(), date: s.date.to_string(), hash: content_hash(&body), body }
        })
        .collect();
    Ok((desired, storage::list::<GarminLink>(&conn)?))
}

fn put_link(db: &Db, link: &Link, deleted: bool, now_ms: i64) -> Result<()> {
    let conn = db.conn();
    let prev = storage::get::<GarminLink>(&conn, &link.session_id)?.map_or(0, |l| l.updated_at);
    let rec = GarminLink {
        id: link.session_id.clone(),
        updated_at: stamp(now_ms, prev),
        deleted,
        workout_id: link.workout_id,
        schedule_id: link.schedule_id,
        date: link.date.clone(),
        hash: link.hash.clone(),
    };
    storage::put(&conn, &rec).map(|_| ())
}

fn is_gone(e: &garmin::Error) -> bool {
    matches!(e, garmin::Error::Http { status: 404, .. })
}

/// Create the workout and schedule it; the link is stored even when scheduling fails
/// (no orphan workout; the next run schedules it again).
async fn create<S: GarminSource>(src: &mut S, db: &Db, d: &Desired, now_ms: i64) -> std::result::Result<(), Stop> {
    let workout_id = src.create_workout(&d.body).await?;
    let sched = src.schedule(workout_id, &d.date).await;
    let link = Link { session_id: d.session_id.clone(), workout_id, schedule_id: sched.as_ref().ok().copied(), date: d.date.clone(), hash: d.hash.clone() };
    put_link(db, &link, false, now_ms)?;
    sched.map(|_| ()).map_err(Stop::from)
}

/// Schedule an existing workout on `date` (removing its old schedule) and store the link.
/// A workout the rider deleted in Garmin Connect is created again.
async fn reschedule<S: GarminSource>(src: &mut S, db: &Db, link: &Link, d: &Desired, now_ms: i64) -> std::result::Result<(), Stop> {
    if let Some(sid) = link.schedule_id {
        src.unschedule(sid).await?;
    }
    match src.schedule(link.workout_id, &d.date).await {
        Ok(sid) => Ok(put_link(db, &Link { schedule_id: Some(sid), date: d.date.clone(), hash: d.hash.clone(), ..link.clone() }, false, now_ms)?),
        Err(e) if is_gone(&e) => create(src, db, d, now_ms).await,
        Err(e) => {
            put_link(db, &Link { schedule_id: None, ..link.clone() }, false, now_ms)?;
            Err(e.into())
        }
    }
}

async fn apply_op<S: GarminSource>(src: &mut S, db: &Db, op: &CalendarOp, desired: &[Desired], c: &mut CalendarCounts, now_ms: i64) -> std::result::Result<(), Stop> {
    match op {
        CalendarOp::Create { desired } => {
            create(src, db, desired, now_ms).await?;
            c.created += 1;
        }
        CalendarOp::Update { link, desired } => {
            match src.update_workout(link.workout_id, &desired.body).await {
                Ok(()) if link.date != desired.date || link.schedule_id.is_none() => reschedule(src, db, link, desired, now_ms).await?,
                Ok(()) => put_link(db, &Link { hash: desired.hash.clone(), ..link.clone() }, false, now_ms)?,
                Err(e) if is_gone(&e) => {
                    if let Some(sid) = link.schedule_id {
                        src.unschedule(sid).await?;
                    }
                    create(src, db, desired, now_ms).await?
                }
                Err(e) => return Err(e.into()),
            }
            c.updated += 1;
        }
        CalendarOp::Reschedule { link, date } => {
            let d = desired.iter().find(|d| d.session_id == link.session_id && &d.date == date).ok_or_else(|| Stop::Other("session not found".into()))?;
            reschedule(src, db, link, d, now_ms).await?;
            c.updated += 1;
        }
        CalendarOp::Remove { link } => {
            if let Some(sid) = link.schedule_id {
                src.unschedule(sid).await?;
            }
            src.delete_workout(link.workout_id).await?;
            put_link(db, link, true, now_ms)?;
            c.removed += 1;
        }
    }
    Ok(())
}

/// 4. Calendar: the next 14 days of planned sessions, kept in step.
async fn calendar<S: GarminSource>(
    src: &mut S,
    db: &Db,
    rides: &Rides,
    report: &mut SyncReport,
    now_ms: i64,
    tz: i32,
) -> std::result::Result<(), Stop> {
    // The rides just pulled change the plan (D-34): send the plan as it is now.
    crate::plan::adapt(&mut db.conn(), now_ms, tz)?;
    let today = Day::of_ms(now_ms, tz);
    let (desired, links) = calendar_plan(db, rides, today, tz)?;
    let links: Vec<Link> = links.iter().map(GarminLink::link).collect();
    for op in reconcile(&desired, &links, &today.to_string()) {
        let mut counts = report.calendar;
        let r = apply_op(src, db, &op, &desired, &mut counts, now_ms).await;
        report.calendar = counts;
        if let Err(e) = r {
            let what = match &op {
                CalendarOp::Create { desired } | CalendarOp::Update { desired, .. } => desired.date.clone(),
                CalendarOp::Reschedule { date, .. } => date.clone(),
                CalendarOp::Remove { link } => link.date.clone(),
            };
            note(report, "Calendar", e.prefixed(&format!("session on {what}")))?;
        }
    }
    report.calendar.orphans += sweep_orphans(src, db).await;
    Ok(())
}

/// Delete the Garmin workouts BikeTo made (description has [`BIKETO_MARK`]) that no live
/// `garminLink` points to: links are lost when the local data and the WebDAV folder are
/// wiped, and the next push creates the workouts again. Runs after the ops, so this run's
/// creations are linked. Workouts without the mark are never touched. Problems are
/// logged, never fail the run. Returns how many were deleted.
async fn sweep_orphans<S: GarminSource>(src: &mut S, db: &Db) -> u32 {
    let linked: std::collections::BTreeSet<i64> = match storage::list::<GarminLink>(&db.conn()) {
        Ok(l) => l.iter().map(|l| l.workout_id).collect(),
        Err(e) => {
            log::warn!("Garmin orphan sweep: cannot read the links: {e}");
            return 0;
        }
    };
    let mut orphans = Vec::new();
    for page in 0..MAX_WORKOUT_PAGES {
        match src.workouts(page * WORKOUT_PAGE, WORKOUT_PAGE).await {
            Ok(list) => {
                let short = list.len() < WORKOUT_PAGE as usize;
                orphans.extend(list.into_iter().filter(|w| w.description.contains(BIKETO_MARK) && !linked.contains(&w.id)).map(|w| w.id));
                if short {
                    break;
                }
            }
            Err(e) => {
                log::warn!("Garmin orphan sweep: cannot list the workouts: {e}");
                break;
            }
        }
    }
    let mut deleted = 0;
    for id in orphans {
        match src.delete_workout(id).await {
            Ok(()) => deleted += 1,
            Err(e) => log::warn!("Garmin orphan sweep: cannot delete workout {id}: {e}"),
        }
    }
    if deleted > 0 {
        log::info!("Garmin orphan sweep: {deleted} old BikeTo workouts removed");
    }
    deleted
}

/// 5. Today's readiness into the state file.
async fn readiness<S: GarminSource>(src: &mut S, st: &mut GarminState, now_ms: i64, tz: i32) -> std::result::Result<(), Stop> {
    st.readiness = src.readiness(&day_of(now_ms, tz)).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Sync commands

#[derive(Clone, Serialize)]
struct SyncEvent<'a> {
    running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<&'a SyncReport>,
}

/// Garmin is signed in on this device.
pub fn is_connected(db: &Db) -> bool {
    load(db).is_some()
}

/// When the last Garmin run of this device happened.
pub fn last_sync_at(db: &Db) -> Option<i64> {
    load(db)?;
    load_state(db)?.last_sync_at
}

/// One Garmin run (part of `sync_all`), with the `garmin:sync` events. `Ok(None)` when
/// another device owns Garmin (nothing is done). Errors only when not connected or
/// during a ride; a second call while one runs waits for it and returns its report.
pub async fn run_now(app: &AppHandle, tz: i32) -> Result<Option<SyncReport>> {
    let db = app.state::<Db>();
    let rides = app.state::<Rides>();
    let sync = app.state::<GarminSync>();
    if load(&db).is_none() {
        return Err("Garmin is not connected".into());
    }
    if rides.riding() {
        return Err("Garmin sync waits until the ride is over".into());
    }
    let _guard = match sync.lock.try_lock() {
        Ok(g) => g,
        // the history import can take an hour: don't hold the other syncs for it
        Err(_) if sync.importing.load(Ordering::SeqCst) => return Err("the full history import is running".into()),
        Err(_) => {
            let _wait = sync.lock.lock().await;
            return load_state(&db).and_then(|s| s.last_result).map(Some).ok_or_else(|| "Garmin is not connected".into());
        }
    };
    // re-checked under the lock: a disconnect may have happened meanwhile
    let session = load(&db).ok_or("Garmin is not connected")?;
    let now = storage::now_ms();
    if !may_run(&db, now)? {
        return Ok(None);
    }
    let mut st = state_or_init(&db, now).unwrap_or_else(|| GarminState::new(now));
    sync.running.store(true, Ordering::SeqCst);
    let _ = app.emit("garmin:sync", SyncEvent { running: true, report: None });
    let mut client = Client::new(session);
    let mut report = run(&mut client, &db, &rides, &mut st, now, tz).await;
    crate::analytics::reanalyze_in_background(app, std::mem::take(&mut report.impacted));
    if client.session_changed() && load(&db).is_some() {
        let _ = save(&db, &client.session);
    }
    store_run(&db, st);
    sync.running.store(false, Ordering::SeqCst);
    let _ = app.emit("garmin:sync", SyncEvent { running: false, report: Some(&report) });
    Ok(Some(report))
}

/// Import every Garmin activity older than the regular pull (D-42), with `garmin:history`
/// progress events. Returns when it is done; an error is the reason it stopped early, and
/// what came in is kept. Never during a ride, nor at the same time as a Garmin sync.
#[tauri::command]
pub async fn garmin_history_import(app: AppHandle, tz_offset_min: Option<i32>) -> Result<HistoryState> {
    let tz = crate::wear::tz(tz_offset_min);
    let db = app.state::<Db>();
    let rides = app.state::<Rides>();
    let sync = app.state::<GarminSync>();
    let interrupted = || {
        if rides.riding() {
            Some("The import stopped because a ride started. Press Import again after it.".to_string())
        } else if load(&db).is_none() {
            Some("The import stopped: Garmin was disconnected.".to_string())
        } else {
            None
        }
    };
    if load(&db).is_none() {
        return Err("Garmin is not connected".into());
    }
    if rides.riding() {
        return Err("The import waits until the ride is over".into());
    }
    if sync.importing.load(Ordering::SeqCst) {
        return Err("The import is already running".into());
    }
    let _guard = sync.lock.lock().await;
    // re-checked under the lock
    let session = load(&db).ok_or("Garmin is not connected")?;
    let now = storage::now_ms();
    if !may_run(&db, now)? {
        return Err(format!("Garmin sync runs on {}", other_device(&db).unwrap_or_default()));
    }
    let mut st = state_or_init(&db, now).unwrap_or_else(|| GarminState::new(now));
    sync.importing.store(true, Ordering::SeqCst);
    let mut client = Client::new(session);
    let gap = std::time::Duration::from_millis(HISTORY_GAP_MS);
    let mut report = SyncReport::default();
    let r = pull_history(&mut client, &db, &mut st, &mut report, now, tz, gap, interrupted, |p| {
        let _ = app.emit("garmin:history", p);
    })
    .await;
    for e in &report.errors {
        log::warn!("Garmin history: {e}");
    }
    if client.session_changed() && load(&db).is_some() {
        let _ = save(&db, &client.session);
    }
    if matches!(r, Err(Stop::Auth(_))) {
        st.auth_expired = true;
    }
    if r.is_ok() {
        let handle = app.clone();
        let filled = tauri::async_runtime::spawn_blocking(move || crate::thresholds::fill_from_files(&handle.state::<Db>(), &handle.state::<Rides>(), now, tz)).await;
        match filled.map_err(|e| e.to_string()).and_then(|x| x) {
            Ok((n, ids)) => {
                if let Some(h) = st.history.as_mut() {
                    h.thresholds = n as u32;
                }
                crate::analytics::reanalyze_in_background(&app, ids);
            }
            Err(e) => log::warn!("Garmin history: past FTP and heart rate values: {e}"),
        }
    }
    let h = st.history.clone().unwrap_or_default();
    store_run(&db, st);
    sync.importing.store(false, Ordering::SeqCst);
    match r {
        Ok(()) => match report.errors.iter().find(|e| e.starts_with("Bikes: ")) {
            Some(e) => Err(format!("The activities are in, but not all bikes could be set. The next sync tries again. {e}")),
            None => Ok(h),
        },
        Err(Stop::Auth(m) | Stop::Other(m)) => Err(m),
    }
}

/// Make this device the one that runs Garmin sync (D-45).
#[tauri::command]
pub fn garmin_take_over(db: State<'_, Db>, sync: State<'_, GarminSync>) -> Result<GarminStatus> {
    if load(&db).is_none() {
        return Err("Garmin is not connected".into());
    }
    take_ownership(&db, storage::now_ms())?;
    Ok(status(&db, &sync))
}

#[cfg(test)]
mod tests;
