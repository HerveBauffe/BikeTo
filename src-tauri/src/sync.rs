//! WebDAV sync (D-09, D-22, D-45) and the `sync_all` orchestration with Garmin.
//!
//! - `webdav.json` (server, user, app password, folder), `sync-index.json` (what the last
//!   sync knew of each remote file) and `device.json` (this device's id and name) are
//!   files in the app data folder, never records, never synced.
//! - The run ([`run`]) is generic over [`RemoteStore`]: [`Client`] in the app,
//!   `FakeStore` in the tests. One run at a time, never during a ride.
//! - Records are compared by `updatedAt` (newest wins, `storage::put_synced`); pulled
//!   records don't count as local changes. Local changes (`storage::put`) start a
//!   WebDAV-only sync 30 s after the last one ([`debounce_task`]).

use crate::analytics;
use crate::garmin::{self, GarminOwner};
use crate::library::StoredWorkout;
use crate::ride::Rides;
use crate::settings::{self, Controls, Preferences, TrainingSettings};
use crate::storage::{self, Db, RawRecord, Record, RiderSettings};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};
use crate::plan::blocking;
use velo_core::activity::Activity;
use velo_core::analytics::Goals;
use velo_core::plan::{Availability, Plan, PlannedSession};
use velo_core::wear::{Bike, Component, Task};
use velo_sync::webdav::{
    self, Client, Cond, DavError, Index, IndexEntry, LocalRec, RemoteRec, RemoteStore, plan_fit, plan_records,
};

type Result<T> = std::result::Result<T, String>;

/// Record kinds synced; each is a folder on the server.
pub const KINDS: &[&str] = &["activity", "workout", "plan", "session", "availability", "bike", "component", "maintenance", "settings", "garminLink", "threshold"];
/// The `settings` ids synced (others, from a newer app, are left alone).
pub const SETTINGS_IDS: &[&str] = &["rider", "goals", "preferences", "training", "controls", "garminOwner"];
/// At most this many requests in flight.
const PARALLEL: usize = 4;
/// A file the server has locked is tried this many times in a run, this far apart.
const LOCK_TRIES: u32 = 3;
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 0 } else { 2 });
/// `sync:progress` is sent for batches larger than this.
const PROGRESS_OVER: usize = 20;
/// Local changes are pushed this long after the last one.
const DEBOUNCE_MS: i64 = 30_000;
/// Garmin `ifDue`: the last Garmin sync is older than this.
const GARMIN_DUE_MS: i64 = 3_600_000;

/// The record `(kind, id)` is synced.
pub fn known(kind: &str, id: &str) -> bool {
    KINDS.contains(&kind) && (kind != "settings" || SETTINGS_IDS.contains(&id)) && !id.is_empty()
}

/// `{kind}/{id}.json`.
pub fn record_path(kind: &str, id: &str) -> String {
    format!("{kind}/{id}.json")
}

/// `{kind}/{id}.json` → `(kind, id)`.
pub fn split_path(path: &str) -> Option<(&str, &str)> {
    let (kind, file) = path.split_once('/')?;
    Some((kind, file.strip_suffix(".json")?))
}

// ---------------------------------------------------------------------------
// Files

/// `webdav.json`: the server as the rider typed it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebdavConfig {
    pub url: String,
    pub user: String,
    pub password: String,
    pub folder: String,
}

/// What a WebDAV run did.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub at: i64,
    pub pulled: u32,
    pub pushed: u32,
    pub fit_pulled: u32,
    pub fit_pushed: u32,
    /// Duplicates tombstoned and plans deleted by the post-pull rules.
    pub merged: u32,
    /// One readable line per problem: "Pull: …", "Push: …", "FIT: …".
    pub errors: Vec<String>,
    /// The connection was lost: files are left for the next sync.
    #[serde(default)]
    pub interrupted: bool,
    /// The rider stopped it: nothing syncs by itself until "Sync now", a saved ride or the next start.
    #[serde(default)]
    pub stopped: bool,
    /// Requests that got no answer in this run.
    #[serde(skip)]
    dropped: u32,
    /// The rides whose record or file came in, to analyse after the run.
    #[serde(skip)]
    rides: BTreeSet<String>,
}

/// After this many requests without an answer, the connection counts as lost.
const DROPS: u32 = 3;
const DROPPED: &str = "no answer, the next sync tries again";
const LOST: &str = "The connection was lost. The next sync picks up where it stopped.";

impl SyncReport {
    /// Add a later pass (the push pass after Garmin).
    fn absorb(&mut self, o: SyncReport) {
        self.pulled += o.pulled;
        self.pushed += o.pushed;
        self.fit_pulled += o.fit_pulled;
        self.fit_pushed += o.fit_pushed;
        self.merged += o.merged;
        self.errors.extend(o.errors);
        self.interrupted |= o.interrupted;
        self.stopped |= o.stopped;
        self.rides.extend(o.rides);
    }
}

/// `sync-index.json`.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncIndex {
    /// DAV root + folder (ends with `/`).
    pub remote_root: String,
    #[serde(default)]
    pub entries: Index,
    /// Activity id → the ETag of its remote FIT.
    #[serde(default)]
    pub fit: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub last_sync_at: Option<i64>,
    #[serde(default)]
    pub last_result: Option<SyncReport>,
    #[serde(default)]
    pub auth_failed: bool,
    /// The local change counter when the last run read the records it pushed.
    #[serde(skip)]
    pub pushed_through: u64,
}

impl SyncIndex {
    pub fn new(remote_root: &str) -> Self {
        SyncIndex { remote_root: remote_root.to_string(), ..Default::default() }
    }
}

/// `device.json`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
}

fn config_path(db: &Db) -> PathBuf {
    db.dir().join("webdav.json")
}

fn index_path(db: &Db) -> PathBuf {
    db.dir().join("sync-index.json")
}

fn device_path(db: &Db) -> PathBuf {
    db.dir().join("device.json")
}

pub fn load_config(db: &Db) -> Option<WebdavConfig> {
    serde_json::from_slice(&std::fs::read(config_path(db)).ok()?).ok()
}

fn save_config(db: &Db, c: &WebdavConfig) -> Result<()> {
    let path = config_path(db);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

pub fn load_index(db: &Db) -> Option<SyncIndex> {
    serde_json::from_slice(&std::fs::read(index_path(db)).ok()?).ok()
}

fn save_index(db: &Db, i: &SyncIndex) -> Result<()> {
    storage::write_atomic(&index_path(db), &serde_json::to_vec(i).map_err(|e| e.to_string())?)
}

/// This device's default name: "Android tablet" on Android, else the host name.
fn default_device_name() -> String {
    if cfg!(target_os = "android") {
        return "Android tablet".into();
    }
    let from_env = std::env::var("HOSTNAME").ok().or_else(|| std::env::var("COMPUTERNAME").ok());
    let from_file = || {
        ["/etc/hostname", "/proc/sys/kernel/hostname"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
    };
    from_env
        .or_else(from_file)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect())
        .unwrap_or_else(|| "Desktop".into())
}

/// This device (`device.json`, created on first need).
pub fn device(db: &Db) -> Device {
    if let Some(d) = std::fs::read(device_path(db)).ok().and_then(|b| serde_json::from_slice::<Device>(&b).ok()) {
        return d;
    }
    let d = Device { id: ulid::Ulid::generate().to_string(), name: default_device_name() };
    if let Err(e) = save_device(db, &d) {
        log::warn!("cannot write device.json: {e}");
    }
    d
}

fn save_device(db: &Db, d: &Device) -> Result<()> {
    storage::write_atomic(&device_path(db), &serde_json::to_vec_pretty(d).map_err(|e| e.to_string())?)
}

// ---------------------------------------------------------------------------
// Applying a record from elsewhere

/// What storing a pulled or restored record did.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Applied {
    /// It was newer (or differed on a tie) and was written.
    pub written: bool,
    /// The record's own `updatedAt`.
    pub updated_at: i64,
}

fn apply_as<T: Record>(conn: &rusqlite::Connection, id: &str, bytes: &[u8]) -> Result<(Applied, bool)> {
    let r: T = serde_json::from_slice(bytes).map_err(|e| format!("unreadable record: {e}"))?;
    if r.id() != id {
        return Err(format!("the record's id ({}) doesn't match its file name", r.id()));
    }
    let written = storage::put_synced(conn, &r)?;
    Ok((Applied { written, updated_at: r.updated_at() }, r.deleted()))
}

/// An activity: the analysis is derived data, so a newer one here stays when the server has the
/// same version of the ride with an older analysis (written by an older app).
fn apply_activity(conn: &rusqlite::Connection, id: &str, bytes: &[u8]) -> Result<(Applied, bool)> {
    if let Ok(mut theirs) = serde_json::from_slice::<Activity>(bytes)
        && theirs.id == id
        && analytics::stale(&theirs)
        && let Some(ours) = storage::get::<Activity>(conn, id)?.filter(|a| a.updated_at == theirs.updated_at && !analytics::stale(a))
    {
        theirs.take_analysis_of(&ours);
        let written = storage::put_synced(conn, &theirs)?;
        return Ok((Applied { written, updated_at: theirs.updated_at }, theirs.deleted));
    }
    apply_as::<Activity>(conn, id, bytes)
}

/// Parse a record's JSON as its kind (and, for `settings`, its id) and store it with
/// [`storage::put_synced`]. A written activity tombstone also removes the local FIT.
pub fn apply_record(db: &Db, kind: &str, id: &str, bytes: &[u8]) -> Result<Applied> {
    let conn = db.conn();
    let (applied, deleted) = match (kind, id) {
        ("activity", _) => apply_activity(&conn, id, bytes)?,
        ("workout", _) => apply_as::<StoredWorkout>(&conn, id, bytes)?,
        ("plan", _) => apply_as::<Plan>(&conn, id, bytes)?,
        ("session", _) => apply_as::<PlannedSession>(&conn, id, bytes)?,
        ("availability", _) => apply_as::<Availability>(&conn, id, bytes)?,
        ("bike", _) => apply_as::<Bike>(&conn, id, bytes)?,
        ("component", _) => apply_as::<Component>(&conn, id, bytes)?,
        ("maintenance", _) => apply_as::<Task>(&conn, id, bytes)?,
        ("garminLink", _) => apply_as::<garmin::GarminLink>(&conn, id, bytes)?,
        ("threshold", _) => apply_as::<velo_core::threshold::Threshold>(&conn, id, bytes)?,
        ("settings", "rider") => apply_as::<RiderSettings>(&conn, id, bytes)?,
        ("settings", "goals") => apply_as::<Goals>(&conn, id, bytes)?,
        ("settings", "preferences") => apply_as::<Preferences>(&conn, id, bytes)?,
        ("settings", "training") => apply_as::<TrainingSettings>(&conn, id, bytes)?,
        ("settings", "controls") => apply_as::<Controls>(&conn, id, bytes)?,
        ("settings", "garminOwner") => apply_as::<GarminOwner>(&conn, id, bytes)?,
        _ => return Err(format!("unknown record {kind}/{id}")),
    };
    if kind == "activity" && deleted && applied.written {
        let _ = std::fs::remove_file(storage::fit_path(db.dir(), id));
    }
    Ok(applied)
}

fn stamp(now_ms: i64, prev: i64) -> i64 {
    now_ms.max(prev + 1)
}

/// The deterministic rules run after records came in (pull, restore), so devices
/// converge (D-45). Returns how many records they merged away.
///
/// - Live activities with the same `garminId`, or of the same sport family starting within
///   the import duplicate window (and not two different Garmin ids): the smallest id stays,
///   takes the RPE, bike, session, workout and Garmin id it lacks, and the other is
///   tombstoned (its local FIT removed). Sessions that counted or refused the removed copy
///   now point at the one that stays.
/// - More than one plan: the newest `createdAt` stays, the others are deleted with their
///   sessions (D-48).
pub fn post_pull(db: &Db, now_ms: i64) -> Result<u32> {
    let mut merged = 0;
    {
        let conn = db.conn();
        let mut acts = storage::list::<Activity>(&conn)?;
        acts.sort_by(|a, b| a.id.cmp(&b.id));
        let mut gone = BTreeSet::new();
        // Removed copy -> the activity that stays.
        let mut kept_as: BTreeMap<String, String> = BTreeMap::new();
        for i in 0..acts.len() {
            if gone.contains(&acts[i].id) {
                continue;
            }
            let mut keeper = acts[i].clone();
            let mut changed = false;
            for other in &acts[i + 1..] {
                if gone.contains(&other.id) {
                    continue;
                }
                let same_garmin = keeper.garmin_id.is_some() && keeper.garmin_id == other.garmin_id;
                let other_garmin = keeper.garmin_id.is_some() && other.garmin_id.is_some() && !same_garmin;
                let dup = same_garmin || (!other_garmin && analytics::is_duplicate(std::slice::from_ref(&keeper), other.sport, other.start_time));
                if !dup {
                    continue;
                }
                macro_rules! fill {
                    ($f:ident) => {
                        if keeper.$f.is_none() && other.$f.is_some() {
                            keeper.$f = other.$f.clone();
                            changed = true;
                        }
                    };
                }
                fill!(rpe);
                fill!(bike_id);
                fill!(session_id);
                fill!(workout_id);
                fill!(garmin_id);
                fill!(garmin_bike);
                let mut t = other.clone();
                t.deleted = true;
                t.updated_at = stamp(now_ms, t.updated_at);
                storage::put(&conn, &t)?;
                let _ = std::fs::remove_file(storage::fit_path(db.dir(), &t.id));
                kept_as.insert(t.id.clone(), keeper.id.clone());
                gone.insert(t.id);
                merged += 1;
            }
            if changed {
                keeper.updated_at = stamp(now_ms, keeper.updated_at);
                storage::put(&conn, &keeper)?;
            }
        }
        if !kept_as.is_empty() {
            for mut s in storage::list::<PlannedSession>(&conn)? {
                let mut changed = false;
                if let Some(to) = s.activity_id.as_ref().and_then(|id| kept_as.get(id)) {
                    s.activity_id = Some(to.clone());
                    changed = true;
                }
                if s.refused.iter().any(|id| kept_as.contains_key(id)) {
                    let mut refused: Vec<String> = Vec::new();
                    for id in &s.refused {
                        let id = kept_as.get(id).unwrap_or(id);
                        if !refused.contains(id) {
                            refused.push(id.clone());
                        }
                    }
                    s.refused = refused;
                    changed = true;
                }
                if changed {
                    s.updated_at = stamp(now_ms, s.updated_at);
                    storage::put(&conn, &s)?;
                }
            }
        }
    }
    let mut conn = db.conn();
    let plans: Vec<Plan> = storage::list::<Plan>(&conn)?;
    if let Some(keep) = plans.iter().max_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id))).map(|p| p.id.clone()) {
        for p in plans.iter().filter(|p| p.id != keep) {
            crate::plan::delete_plan(&mut conn, &p.id, now_ms)?;
            merged += 1;
        }
    }
    Ok(merged)
}

// ---------------------------------------------------------------------------
// The run

/// Why a run stopped early.
enum Fatal {
    /// The rider said so.
    Stopped,
    Auth,
    Stop(String),
    /// No connection to the server.
    Lost,
}

/// Note a per-file problem and go on, unless it is an auth error or the connection is lost.
fn soft(report: &mut SyncReport, step: &str, what: &str, e: DavError) -> std::result::Result<(), Fatal> {
    match e {
        DavError::Auth => Err(Fatal::Auth),
        DavError::Network(m) => {
            log::warn!("sync: {what}: {m}");
            report.dropped += 1;
            if report.dropped >= DROPS {
                return Err(Fatal::Lost);
            }
            report.errors.push(format!("{step}: {what}: {DROPPED}"));
            Ok(())
        }
        e => {
            report.errors.push(format!("{step}: {what}: {e}"));
            Ok(())
        }
    }
}

/// `format.json`: created when missing; a newer format stops.
async fn ensure_format<S: RemoteStore>(s: &S) -> std::result::Result<(), Fatal> {
    let bytes = match s.get("format.json").await {
        Ok((b, _)) => b,
        Err(DavError::NotFound) => match s.put("format.json", webdav::format_json(), Cond::IfNoneMatch).await {
            Ok(_) => return Ok(()),
            Err(DavError::Precondition) => s.get("format.json").await.map_err(fatal)?.0,
            Err(e) => return Err(fatal(e)),
        },
        Err(e) => return Err(fatal(e)),
    };
    match webdav::read_format(&bytes) {
        Ok(f) if f > webdav::FORMAT => Err(Fatal::Stop("This folder was written by a newer BikeTo".into())),
        Ok(_) => Ok(()),
        Err(m) => Err(Fatal::Stop(m)),
    }
}

fn fatal(e: DavError) -> Fatal {
    match e {
        DavError::Auth => Fatal::Auth,
        DavError::Network(m) => {
            log::warn!("sync: {m}");
            Fatal::Lost
        }
        e => Fatal::Stop(format!("cannot reach the folder: {e}")),
    }
}

/// The remote side after listing.
struct Listing {
    records: Vec<RemoteRec>,
    fit: Vec<RemoteRec>,
    /// Folders listed without error (records of others are left out of this run).
    ok: BTreeSet<String>,
    /// Folders that exist.
    dirs: BTreeSet<String>,
}

async fn list_remote<S: RemoteStore>(s: &S, report: &mut SyncReport) -> std::result::Result<Listing, Fatal> {
    let root = s.list("").await.map_err(fatal)?;
    let dirs: BTreeSet<String> = root.into_iter().filter(|e| e.is_dir).map(|e| e.name).collect();
    let mut out = Listing { records: vec![], fit: vec![], ok: BTreeSet::new(), dirs: dirs.clone() };
    for kind in KINDS.iter().copied().chain(["fit"]) {
        if !dirs.contains(kind) {
            out.ok.insert(kind.to_string());
            continue;
        }
        let entries = match s.list(kind).await {
            Ok(e) => e,
            Err(DavError::NotFound) => vec![],
            Err(e) => {
                soft(report, "List", kind, e)?;
                continue;
            }
        };
        out.ok.insert(kind.to_string());
        for e in entries.into_iter().filter(|e| !e.is_dir) {
            if kind == "fit" {
                if e.name.ends_with(".fit") {
                    out.fit.push(RemoteRec { path: format!("fit/{}", e.name), etag: e.etag });
                }
            } else if let Some(id) = e.name.strip_suffix(".json")
                && known(kind, id)
            {
                out.records.push(RemoteRec { path: record_path(kind, id), etag: e.etag });
            }
        }
    }
    Ok(out)
}

/// Local records of the synced kinds whose folder was listed, by path.
fn local_records(db: &Db, ok: &BTreeSet<String>) -> Result<BTreeMap<String, RawRecord>> {
    Ok(storage::list_raw(&db.conn())?
        .into_iter()
        .filter(|r| known(&r.kind, &r.id) && ok.contains(&r.kind))
        .map(|r| (record_path(&r.kind, &r.id), r))
        .collect())
}

fn local_recs(local: &BTreeMap<String, RawRecord>) -> Vec<LocalRec> {
    local.iter().map(|(p, r)| LocalRec { path: p.clone(), updated_at: r.updated_at }).collect()
}

/// Progress over a batch: `(done, total)`, reported only for large batches.
type Progress<'a> = &'a (dyn Fn(u32, u32) + Sync);

fn tick(progress: Progress<'_>, done: usize, total: usize) {
    if total > PROGRESS_OVER {
        progress(done as u32, total as u32);
    }
}

/// One WebDAV run. `full = false` is the push-only
/// pass (steps 5–6) after a Garmin run. Never fails: problems go into the report; an
/// auth error or an unusable `format.json` stops the run. Updates `idx` (the caller
/// saves it).
#[allow(clippy::too_many_arguments)]
pub async fn run<S: RemoteStore>(
    s: &S,
    db: &Db,
    rides: &Rides,
    idx: &mut SyncIndex,
    now_ms: i64,
    full: bool,
    progress: Progress<'_>,
    stop: &AtomicBool,
) -> SyncReport {
    let mut report = SyncReport { at: now_ms, ..Default::default() };
    idx.pushed_through = storage::change_count();
    let done = until(stop, steps(s, db, rides, idx, now_ms, full, progress, &mut report)).await;
    match done.unwrap_or(Err(Fatal::Stopped)) {
        Ok(()) => idx.auth_failed = false,
        Err(Fatal::Stopped) => {
            report.stopped = true;
            // what changed here meanwhile waits for the next sync too
            idx.pushed_through = storage::change_count();
        }
        Err(Fatal::Auth) => {
            idx.auth_failed = true;
            report.errors.push("Sync: Wrong user or app password".into());
        }
        Err(Fatal::Stop(m)) => report.errors.push(format!("Sync: {m}")),
        Err(Fatal::Lost) => {
            report.errors.retain(|e| !e.ends_with(DROPPED));
            report.errors.push(LOST.into());
            report.interrupted = true;
        }
    }
    idx.last_sync_at = Some(now_ms);
    idx.last_result = Some(report.clone());
    report
}

#[allow(clippy::too_many_arguments)]
async fn steps<S: RemoteStore>(
    s: &S,
    db: &Db,
    rides: &Rides,
    idx: &mut SyncIndex,
    now_ms: i64,
    full: bool,
    progress: Progress<'_>,
    report: &mut SyncReport,
) -> std::result::Result<(), Fatal> {
    // 1. Root and format.json
    if full {
        if let Err(e) = s.mkcol("").await {
            return Err(fatal(e));
        }
        ensure_format(s).await?;
    }
    // 2. List
    let listing = list_remote(s, report).await?;
    let etags: BTreeMap<&str, Option<String>> = listing.records.iter().map(|r| (r.path.as_str(), r.etag.clone())).collect();
    let mut dirs = listing.dirs.clone();

    // 3. Pull
    if full {
        let local = local_records(db, &listing.ok).map_err(Fatal::Stop)?;
        let fetch = plan_records(&local_recs(&local), &listing.records, &idx.entries).fetch;
        let mut done = 0;
        let mut stop = None;
        'pull: for chunk in fetch.chunks(PARALLEL) {
            let got = join_all(chunk.iter().map(|p| async move { (p, s.get(p).await) })).await;
            for (path, r) in got {
                let (kind, id) = split_path(path).unwrap_or_default();
                let bytes = match r {
                    Ok((b, _)) => b,
                    Err(DavError::NotFound) => continue, // deleted meanwhile
                    Err(e) => {
                        if let Err(f) = soft(report, "Pull", path, e) {
                            stop = Some(f);
                            break 'pull;
                        }
                        continue;
                    }
                };
                let etag = etags.get(path.as_str()).cloned().flatten();
                match apply_record(db, kind, id, &bytes) {
                    Ok(a) => {
                        if a.written {
                            report.pulled += 1;
                            if kind == "activity" {
                                report.rides.insert(id.to_string());
                            }
                        }
                        idx.entries.insert(path.clone(), IndexEntry { etag, updated_at: a.updated_at });
                    }
                    Err(e) => {
                        report.errors.push(format!("Pull: {path}: {e}"));
                        // not refetched until it changes; not overwritten unless edited here
                        let updated_at = local.get(path).map_or(0, |r| r.updated_at);
                        idx.entries.insert(path.clone(), IndexEntry { etag, updated_at });
                    }
                }
            }
            done += chunk.len();
            tick(progress, done, fetch.len());
        }
        // 4. Post-pull rules
        if report.pulled > 0 {
            match post_pull(db, now_ms) {
                Ok(n) => report.merged += n,
                Err(e) => report.errors.push(format!("Pull: {e}")),
            }
        }
        if report.pulled > 0 {
            settings::load_into(&db.conn(), rides);
        }
        if let Some(f) = stop {
            return Err(f);
        }
    }

    // 5. Push records
    let pulled = report.pulled;
    idx.pushed_through = storage::change_count();
    let local = local_records(db, &listing.ok).map_err(Fatal::Stop)?;
    let push = plan_records(&local_recs(&local), &listing.records, &idx.entries).push;
    for kind in push.iter().filter_map(|p| split_path(p)).map(|(k, _)| k).collect::<BTreeSet<_>>() {
        if !dirs.contains(kind) {
            match s.mkcol(kind).await {
                Ok(()) => {
                    dirs.insert(kind.to_string());
                }
                Err(e) => soft(report, "Push", kind, e)?,
            }
        }
    }
    let mut done = 0;
    let mut queue = push.clone();
    for attempt in 1..=LOCK_TRIES {
        let mut locked = vec![];
        for chunk in queue.chunks(PARALLEL) {
            let outs = join_all(chunk.iter().map(|path| {
                let rec = &local[path];
                let cond = match (etags.get(path.as_str()), idx.entries.get(path)) {
                    (None, _) => Cond::IfNoneMatch,
                    (Some(_), Some(IndexEntry { etag: Some(e), .. })) => Cond::IfMatch(e.clone()),
                    (Some(Some(listed)), _) => Cond::IfMatch(listed.clone()),
                    (Some(None), _) => Cond::None,
                };
                push_one(s, db, path, rec, cond)
            }))
            .await;
            for (path, out) in chunk.iter().zip(outs) {
                match out {
                    Ok(o) => {
                        report.pushed += u32::from(o.pushed);
                        report.pulled += u32::from(o.pulled);
                        if let Some(("activity", id)) = split_path(path).filter(|_| o.pulled) {
                            report.rides.insert(id.to_string());
                        }
                        idx.entries.insert(path.clone(), IndexEntry { etag: o.etag, updated_at: o.updated_at });
                    }
                    Err(PushErr::Dav(DavError::Locked(_))) if attempt < LOCK_TRIES => locked.push(path.clone()),
                    Err(PushErr::Dav(e)) => soft(report, "Push", path, e)?,
                    Err(PushErr::Local(m)) => report.errors.push(format!("Push: {path}: {m}")),
                }
            }
            done += chunk.len();
            tick(progress, done.min(push.len()), push.len());
        }
        if locked.is_empty() {
            break;
        }
        tokio::time::sleep(LOCK_WAIT).await;
        queue = locked;
    }

    // A push can bring back a newer record.
    if report.pulled > pulled {
        settings::load_into(&db.conn(), rides);
    }

    // 6. FIT files
    if listing.ok.contains("fit") {
        fit_step(s, db, idx, &listing.fit, &mut dirs, progress, report).await?;
    }
    Ok(())
}

struct PushOut {
    etag: Option<String>,
    /// The index's `updatedAt`: ours when pushed, the server's when it was newer.
    updated_at: i64,
    pushed: bool,
    /// The server's version was newer and was stored here.
    pulled: bool,
}

enum PushErr {
    Dav(DavError),
    Local(String),
}

/// PUT one record; on 412 (a concurrent writer) GET it, store it if newer, and PUT once
/// more if ours is still newer.
async fn push_one<S: RemoteStore>(s: &S, db: &Db, path: &str, rec: &RawRecord, cond: Cond) -> std::result::Result<PushOut, PushErr> {
    let body = rec.json.as_bytes().to_vec();
    match s.put(path, body.clone(), cond).await {
        Ok(etag) => return Ok(PushOut { etag, updated_at: rec.updated_at, pushed: true, pulled: false }),
        Err(DavError::Precondition) => {}
        Err(e) => return Err(PushErr::Dav(e)),
    }
    let (theirs, their_etag) = match s.get(path).await {
        Ok(x) => x,
        Err(DavError::NotFound) => {
            let etag = s.put(path, body, Cond::IfNoneMatch).await.map_err(PushErr::Dav)?;
            return Ok(PushOut { etag, updated_at: rec.updated_at, pushed: true, pulled: false });
        }
        Err(e) => return Err(PushErr::Dav(e)),
    };
    let applied = apply_record(db, &rec.kind, &rec.id, &theirs).map_err(PushErr::Local)?;
    if rec.updated_at > applied.updated_at {
        let cond = their_etag.map_or(Cond::None, Cond::IfMatch);
        let etag = s.put(path, body, cond).await.map_err(PushErr::Dav)?;
        return Ok(PushOut { etag, updated_at: rec.updated_at, pushed: true, pulled: applied.written });
    }
    Ok(PushOut { etag: their_etag, updated_at: applied.updated_at, pushed: false, pulled: applied.written })
}

#[allow(clippy::too_many_arguments)]
async fn fit_step<S: RemoteStore>(
    s: &S,
    db: &Db,
    idx: &mut SyncIndex,
    remote: &[RemoteRec],
    dirs: &mut BTreeSet<String>,
    progress: Progress<'_>,
    report: &mut SyncReport,
) -> std::result::Result<(), Fatal> {
    let all = storage::list_all::<Activity>(&db.conn()).map_err(Fatal::Stop)?;
    let live: Vec<(String, bool)> = all
        .iter()
        .filter(|a| !a.deleted)
        .map(|a| (a.id.clone(), storage::fit_path(db.dir(), &a.id).exists()))
        .collect();
    let dead: Vec<String> = all.iter().filter(|a| a.deleted).map(|a| a.id.clone()).collect();
    let fit_rel = |id: &str| format!("fit/{id}.fit");
    let mut plan = plan_fit(&live, &dead, remote);
    // A ride's file changes once, when the watch's heart rate is written into it (D-42).
    for a in all.iter().filter(|a| !a.deleted && a.watch_hr == Some(true)) {
        let path = storage::fit_path(db.dir(), &a.id);
        let Some(there) = remote.iter().find(|r| r.path == fit_rel(&a.id)) else { continue };
        if !path.exists() {
            continue;
        }
        if storage::fit_changed(db.dir(), &a.id) {
            plan.push.push(a.id.clone());
        } else if match idx.fit.get(&a.id) {
            None => true,
            Some(known) => known.is_some() && there.etag.is_some() && *known != there.etag,
        } {
            plan.fetch.push(a.id.clone());
        }
    }

    if !plan.push.is_empty() && !dirs.contains("fit") {
        match s.mkcol("fit").await {
            Ok(()) => {
                dirs.insert("fit".into());
            }
            Err(e) => return soft(report, "FIT", "fit", e),
        }
    }
    let mut done = 0;
    for chunk in plan.push.chunks(PARALLEL) {
        let mut files = Vec::new();
        for id in chunk {
            match std::fs::read(storage::fit_path(db.dir(), id)) {
                Ok(b) => files.push((id, b)),
                Err(e) => report.errors.push(format!("FIT: {id}: cannot read the local file: {e}")),
            }
        }
        let outs = join_all(files.into_iter().map(|(id, bytes)| async move { (id, s.put(&fit_rel(id), bytes, Cond::None).await) })).await;
        for (id, out) in outs {
            match out {
                Ok(etag) => {
                    report.fit_pushed += 1;
                    storage::clear_fit_changed(db.dir(), id);
                    idx.fit.insert(id.clone(), etag);
                }
                Err(e) => soft(report, "FIT", &fit_rel(id), e)?,
            }
        }
        done += chunk.len();
        tick(progress, done, plan.push.len());
    }
    let mut done = 0;
    let mut stop = None;
    'fetch: for chunk in plan.fetch.chunks(PARALLEL) {
        let outs = join_all(chunk.iter().map(|id| async move { s.get(&fit_rel(id)).await })).await;
        for (id, out) in chunk.iter().zip(outs) {
            match out {
                Ok((bytes, etag)) => match storage::write_atomic(&storage::fit_path(db.dir(), id), &bytes) {
                    Ok(()) => {
                        report.fit_pulled += 1;
                        report.rides.insert(id.clone());
                        // as listed, which is what the next sync compares with
                        let listed = remote.iter().find(|r| r.path == fit_rel(id)).and_then(|r| r.etag.clone());
                        idx.fit.insert(id.clone(), listed.or(etag));
                    }
                    Err(e) => report.errors.push(format!("FIT: {id}: {e}")),
                },
                Err(e) => {
                    if let Err(f) = soft(report, "FIT", &fit_rel(id), e) {
                        stop = Some(f);
                        break 'fetch;
                    }
                }
            }
        }
        done += chunk.len();
        tick(progress, done, plan.fetch.len());
    }
    let delete = if stop.is_none() { plan.delete.as_slice() } else { &[] };
    for id in delete {
        match s.delete(&fit_rel(id)).await {
            Ok(()) => {
                idx.fit.remove(id);
            }
            Err(e) => soft(report, "FIT", &fit_rel(id), e)?,
        }
    }
    stop.map_or(Ok(()), Err)
}

// ---------------------------------------------------------------------------
// Connecting

const UNREACHABLE: &str = "Can't reach the server. Check its address and your connection.";

/// A readable line for a connection test.
fn readable(e: &DavError) -> String {
    match e {
        DavError::Auth => "Wrong user or app password".into(),
        DavError::Network(m) => {
            log::warn!("sync: {m}");
            UNREACHABLE.into()
        }
        _ => "Not a WebDAV folder".into(),
    }
}

/// Android 17 lets an app reach a server at home only once the rider agrees.
async fn may_reach(app: &AppHandle, cfg: &WebdavConfig) -> Result<()> {
    if webdav::on_local_network(&cfg.url).await && !crate::phone::local_network(app).await {
        return Err("Your server is on your local network, and BikeTo may not use it. Allow it in the Android settings: Apps, BikeTo, Permissions, Nearby devices.".into());
    }
    Ok(())
}

/// Find the DAV root (Nextcloud form first, then the URL as is), create the folder and
/// `format.json`. Returns the remote root (DAV root + folder, ending with `/`).
async fn connect(app: &AppHandle, cfg: &WebdavConfig) -> Result<String> {
    may_reach(app, cfg).await?;
    let url = webdav::normalize_url(&cfg.url);
    let nc = Client::new(&webdav::dav_root(&url, &cfg.user), &cfg.user, &cfg.password);
    let dav = match nc.list("").await {
        Ok(_) => nc,
        Err(DavError::NotFound | DavError::Parse(_) | DavError::Http(..)) if !url.contains("/remote.php/") => {
            let plain = nc.at(&webdav::plain_root(&url));
            plain.list("").await.map_err(|e| readable(&e))?;
            plain
        }
        Err(e) => return Err(readable(&e)),
    };
    let mut acc = String::new();
    for seg in cfg.folder.split('/').filter(|s| !s.is_empty()) {
        acc = if acc.is_empty() { seg.to_string() } else { format!("{acc}/{seg}") };
        dav.mkcol(&acc).await.map_err(|e| readable(&e))?;
    }
    let root = webdav::join(dav.base(), &cfg.folder, true);
    let folder = dav.at(&root);
    folder.list("").await.map_err(|e| readable(&e))?;
    match ensure_format(&folder).await {
        Ok(()) => Ok(root),
        Err(Fatal::Auth) => Err("Wrong user or app password".into()),
        Err(Fatal::Stopped) => Err("Stopped".into()),
        Err(Fatal::Lost) => Err(UNREACHABLE.into()),
        Err(Fatal::Stop(m)) if m.contains("newer") => Err("Folder written by a newer BikeTo".into()),
        Err(Fatal::Stop(_)) => Err("Not a WebDAV folder".into()),
    }
}

// ---------------------------------------------------------------------------
// Managed state, status

/// Managed state: one WebDAV run at a time, one `sync_all` at a time.
#[derive(Default)]
pub struct WebdavSync {
    run_lock: tokio::sync::Mutex<()>,
    all_lock: tokio::sync::Mutex<()>,
    running: AtomicBool,
    /// The rider disconnected: the run under way stops.
    stop: AtomicBool,
    last_all: Mutex<Option<AllReport>>,
    /// The change counter the last run pushed through (the debounce compares with it).
    pushed_through: AtomicU64,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub configured: bool,
    pub url: Option<String>,
    pub user: Option<String>,
    pub folder: Option<String>,
    pub device_name: String,
    pub last_sync_at: Option<i64>,
    pub last_result: Option<SyncReport>,
    pub syncing: bool,
    pub auth_failed: bool,
}

fn status(db: &Db, ws: &WebdavSync) -> SyncStatus {
    let cfg = load_config(db);
    let idx = cfg.as_ref().and_then(|_| load_index(db));
    SyncStatus {
        configured: cfg.is_some(),
        url: cfg.as_ref().map(|c| c.url.clone()),
        user: cfg.as_ref().map(|c| c.user.clone()),
        folder: cfg.as_ref().map(|c| c.folder.clone()),
        device_name: device(db).name,
        last_sync_at: idx.as_ref().and_then(|i| i.last_sync_at),
        last_result: idx.as_ref().and_then(|i| i.last_result.clone()),
        syncing: ws.running.load(Ordering::SeqCst),
        auth_failed: idx.as_ref().is_some_and(|i| i.auth_failed),
    }
}

#[derive(Clone, Serialize)]
struct WebdavEvent<'a> {
    running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<&'a SyncReport>,
}

#[derive(Clone, Copy, Serialize)]
struct ProgressEvent {
    done: u32,
    total: u32,
}

/// The result of `work`, or `None` as soon as `stop` is set. What was written so far stays: each
/// record and file is written whole.
async fn until<T>(stop: &AtomicBool, work: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        while !stop.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        biased;
        () = stopped => None,
        r = work => Some(r),
    }
}

/// One WebDAV pass with the stored config. `prev` (the full pass) is merged into a
/// push pass's report. `None` when not configured.
async fn webdav_pass(app: &AppHandle, full: bool, prev: Option<SyncReport>) -> Option<SyncReport> {
    let db = app.state::<Db>();
    let rides = app.state::<Rides>();
    let ws = app.state::<WebdavSync>();
    let _guard = ws.run_lock.lock().await;
    // before the settings are read: disconnecting removes them first, then says stop
    ws.stop.store(false, Ordering::SeqCst);
    let cfg = load_config(&db)?;
    let now = storage::now_ms();
    let mut idx = match load_index(&db).filter(|i| !i.remote_root.is_empty()) {
        Some(i) => {
            if let Err(m) = may_reach(app, &cfg).await {
                let mut r = prev.unwrap_or(SyncReport { at: now, ..Default::default() });
                r.errors.push(format!("Sync: {m}"));
                return Some(r);
            }
            i
        }
        None => match connect(app, &cfg).await {
            Ok(root) => SyncIndex::new(&root),
            Err(m) => {
                let mut r = prev.unwrap_or(SyncReport { at: now, ..Default::default() });
                r.errors.push(format!("Sync: {m}"));
                return Some(r);
            }
        },
    };
    ws.running.store(true, Ordering::SeqCst);
    let _ = app.emit("sync:webdav", WebdavEvent { running: true, report: None });
    let client = Client::new(&idx.remote_root, &cfg.user, &cfg.password);
    // A long run keeps the screen on: Android cuts the network of an app behind a dark screen.
    let awake = AtomicBool::new(false);
    let progress = |done: u32, total: u32| {
        if !awake.swap(true, Ordering::SeqCst) {
            crate::phone::send(app, crate::phone::Msg::KeepAwake(true));
        }
        let _ = app.emit("sync:progress", ProgressEvent { done, total });
    };
    let mut report = run(&client, &db, &rides, &mut idx, now, full, &progress, &ws.stop).await;
    if !report.rides.is_empty() {
        let (app, ids) = (app.clone(), report.rides.clone());
        let read = tauri::async_runtime::spawn_blocking(move || {
            let ws = app.state::<WebdavSync>();
            analytics::analyse_pulled(&app.state::<Db>(), now, ids, &|| !ws.stop.load(Ordering::SeqCst))
        });
        match read.await {
            Ok(n) => log::info!("sync: {n} rides analysed"),
            Err(e) => log::warn!("sync: the analysis of the new rides failed: {e}"),
        }
        report.stopped = ws.stop.load(Ordering::SeqCst);
        idx.last_result = Some(report.clone());
    }
    if awake.load(Ordering::SeqCst) {
        crate::phone::send(app, crate::phone::Msg::KeepAwake(false));
    }
    if let Some(mut p) = prev {
        p.absorb(report);
        report = p;
        idx.last_result = Some(report.clone());
    }
    ws.pushed_through.store(idx.pushed_through, Ordering::SeqCst);
    // not written back when the rider disconnected (or changed server) meanwhile
    if load_config(&db).is_some_and(|c| c == cfg)
        && let Err(e) = save_index(&db, &idx)
    {
        log::warn!("cannot write sync-index.json: {e}");
    }
    ws.running.store(false, Ordering::SeqCst);
    let _ = app.emit("sync:webdav", WebdavEvent { running: false, report: Some(&report) });
    Some(report)
}

/// When Garmin runs in `sync_all`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GarminMode {
    IfDue,
    Always,
    Never,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllReport {
    pub webdav: Option<SyncReport>,
    pub garmin: Option<garmin::SyncReport>,
}

/// WebDAV (if configured) → Garmin (if connected, owner, and due or `always`) → a WebDAV
/// push pass if the Garmin run changed records. A second caller waits and gets the same
/// result.
pub async fn sync_all_now(app: &AppHandle, mode: GarminMode, tz_offset_min: Option<i32>) -> Result<AllReport> {
    let tz = crate::wear::tz(tz_offset_min);
    if app.state::<Rides>().riding() {
        return Err("Sync waits until the ride is over".into());
    }
    let ws = app.state::<WebdavSync>();
    let _guard = match ws.all_lock.try_lock() {
        Ok(g) => g,
        Err(_) => {
            let _wait = ws.all_lock.lock().await;
            return Ok(ws.last_all.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default());
        }
    };
    let db = app.state::<Db>();
    let mut webdav = webdav_pass(app, true, None).await;
    let mut garmin_report = None;
    let due = match mode {
        GarminMode::Never => false,
        GarminMode::Always => true,
        GarminMode::IfDue => garmin::last_sync_at(&db).is_none_or(|t| storage::now_ms() - t > GARMIN_DUE_MS),
    };
    let stopped = webdav.as_ref().is_some_and(|r| r.stopped);
    if due && !stopped && garmin::is_connected(&db) {
        let before = storage::change_count();
        match garmin::run_now(app, tz).await {
            Ok(r) => garmin_report = r,
            Err(e) => log::info!("Garmin sync skipped: {e}"),
        }
        let auth_ok = load_index(&db).is_none_or(|i| !i.auth_failed);
        if storage::change_count() != before && webdav.is_some() && auth_ok {
            webdav = webdav_pass(app, false, webdav).await;
        }
    }
    let all = AllReport { webdav, garmin: garmin_report };
    *ws.last_all.lock().unwrap_or_else(|e| e.into_inner()) = Some(all.clone());
    Ok(all)
}

/// Background task (started in `setup`): a WebDAV-only sync 30 s after the last local
/// change, when configured and not riding.
pub async fn debounce_task(app: AppHandle) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let ws = app.state::<WebdavSync>();
        if storage::change_count() == ws.pushed_through.load(Ordering::SeqCst) {
            continue;
        }
        if storage::now_ms() - storage::last_change_ms() < DEBOUNCE_MS {
            continue;
        }
        let db = app.state::<Db>();
        if app.state::<Rides>().riding() || load_config(&db).is_none() {
            continue;
        }
        // stopped by the rider, and no sync since
        if ws.stop.load(Ordering::SeqCst) {
            continue;
        }
        if let Err(e) = sync_all_now(&app, GarminMode::Never, None).await {
            log::info!("background sync skipped: {e}");
        }
    }
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn sync_status(app: AppHandle) -> Result<SyncStatus> {
    let handle = app.clone();
    blocking(app, move |db| {
        let ws = handle.state::<WebdavSync>();
        Ok(status(db, &ws))
    })
    .await
}

/// Test the connection (DAV root, folder, `format.json`) and save it.
#[tauri::command]
pub async fn sync_configure(
    app: AppHandle,
    db: State<'_, Db>,
    ws: State<'_, WebdavSync>,
    url: String,
    user: String,
    password: String,
    folder: Option<String>,
) -> Result<SyncStatus> {
    let folder = folder.unwrap_or_default();
    let folder = folder.trim().trim_matches('/');
    let cfg = WebdavConfig {
        url: url.trim().to_string(),
        user: user.trim().to_string(),
        password,
        folder: if folder.is_empty() { webdav::DEFAULT_FOLDER.into() } else { folder.to_string() },
    };
    if cfg.url.is_empty() || cfg.user.is_empty() || cfg.password.is_empty() {
        return Err("Server URL, user and app password are needed".into());
    }
    let root = connect(&app, &cfg).await?;
    let _guard = ws.run_lock.lock().await;
    let idx = match load_index(&db) {
        Some(i) if i.remote_root == root => SyncIndex { auth_failed: false, ..i },
        _ => SyncIndex::new(&root),
    };
    save_index(&db, &idx)?;
    save_config(&db, &cfg)?;
    Ok(status(&db, &ws))
}

/// Forget the server and the index, and stop the run under way; local data stays.
#[tauri::command]
pub async fn sync_disconnect(db: State<'_, Db>, ws: State<'_, WebdavSync>) -> Result<SyncStatus> {
    let _ = std::fs::remove_file(config_path(&db));
    let _ = std::fs::remove_file(index_path(&db));
    ws.stop.store(true, Ordering::SeqCst);
    Ok(status(&db, &ws))
}

/// Stop the run under way; the server and what came through stay. The next sync goes on from there.
#[tauri::command]
pub async fn sync_stop(ws: State<'_, WebdavSync>) -> Result<()> {
    // only a run under way: said too late, it would hold back the next ones
    if ws.all_lock.try_lock().is_err() {
        ws.stop.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Rename this device (1–40 characters); also renames it in `settings/garminOwner` when
/// it owns Garmin.
#[tauri::command]
pub fn sync_device_name_set(db: State<'_, Db>, ws: State<'_, WebdavSync>, name: String) -> Result<SyncStatus> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0 || n > 40 {
        return Err("The device name must be 1 to 40 characters".into());
    }
    let mut d = device(&db);
    d.name = name.to_string();
    save_device(&db, &d)?;
    garmin::rename_owner(&db, &d, storage::now_ms())?;
    Ok(status(&db, &ws))
}

#[tauri::command]
pub async fn sync_all(app: AppHandle, garmin: GarminMode, tz_offset_min: Option<i32>) -> Result<AllReport> {
    sync_all_now(&app, garmin, tz_offset_min).await
}

#[cfg(test)]
mod tests;
