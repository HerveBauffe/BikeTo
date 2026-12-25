//! Local storage (D-22): one SQLite file in the app data dir.
//!
//! Every entity is a JSON document in the generic `records` table
//! (`kind, id, updated_at, deleted, sort_key, json`), ready for the optional WebDAV
//! sync (D-09: one file per entity, newest `updated_at` wins, tombstones). The ride
//! journal (crash recovery) is local-only and never synced.
//!
//! All SQL lives here; the functions take a `&Connection` so they can be tested on
//! an in-memory database.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use velo_core::activity::Activity;
use velo_core::analytics::fit_import::{self, Decoded};
use velo_core::ride::{Sample, Snapshot};

pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Schema migrations, applied in order; `PRAGMA user_version` = number applied.
/// Append new steps; never edit an existing one.
const MIGRATIONS: &[&str] = &[
    // 1: generic records + ride journal
    "CREATE TABLE records (
        kind TEXT NOT NULL,
        id TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        sort_key INTEGER NOT NULL DEFAULT 0,
        json TEXT NOT NULL,
        PRIMARY KEY (kind, id)
    ) WITHOUT ROWID;
    CREATE INDEX records_by_kind_sort ON records (kind, deleted, sort_key DESC);
    CREATE INDEX records_by_kind_updated ON records (kind, updated_at);
    CREATE TABLE ride_journal (
        ride_id TEXT PRIMARY KEY,
        meta TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE ride_journal_samples (
        ride_id TEXT NOT NULL,
        idx INTEGER NOT NULL,
        json TEXT NOT NULL,
        PRIMARY KEY (ride_id, idx)
    ) WITHOUT ROWID;",
];

/// Bring the schema up to date.
pub fn migrate(conn: &mut Connection) -> rusqlite::Result<u32> {
    let current: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(MIGRATIONS.len() as u32)
}

/// Open (or create) and migrate a database file.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> rusqlite::Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Managed state: the connection and the app data dir (FIT files live in `activities/`).
pub struct Db {
    conn: Mutex<Connection>,
    dir: PathBuf,
    /// The last ride file read ([`Db::ride_file`]).
    last_ride: Mutex<Option<RideFile>>,
}

/// A ride's file as it was read, and what says that it is still that one.
struct RideFile {
    path: PathBuf,
    seen: (Option<std::time::SystemTime>, u64),
    data: Arc<Decoded>,
}

impl Db {
    pub fn new(conn: Connection, dir: PathBuf) -> Self {
        Self { conn: Mutex::new(conn), dir, last_ride: Mutex::new(None) }
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of ride `id`, decoded; `None` when there is none on this device. The last one is
    /// kept: a ride's page asks for it several times at once, and those after the first wait
    /// for it. A file that changed (the watch's heart rate, D-42) is read again.
    pub fn ride_file(&self, id: &str) -> Result<Option<Arc<Decoded>>> {
        let path = fit_path(&self.dir, id);
        let mut last = self.last_ride.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(meta) = std::fs::metadata(&path) else { return Ok(None) };
        let seen = (meta.modified().ok(), meta.len());
        if let Some(f) = last.as_ref().filter(|f| f.path == path && f.seen == seen) {
            return Ok(Some(f.data.clone()));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the FIT file: {e}"))?;
        let data = Arc::new(fit_import::decode(&bytes).map_err(|e| e.to_string())?);
        *last = Some(RideFile { path, seen, data: data.clone() });
        Ok(Some(data))
    }
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Generic records

/// An entity stored as a JSON document (D-09).
pub trait Record: Serialize + DeserializeOwned {
    const KIND: &'static str;
    fn id(&self) -> std::borrow::Cow<'_, str>;
    fn updated_at(&self) -> i64;
    fn deleted(&self) -> bool;
    /// Listing order (newest first). Defaults to `updated_at`.
    fn sort_key(&self) -> i64 {
        self.updated_at()
    }
}

impl Record for Activity {
    const KIND: &'static str = "activity";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        self.start_time
    }
}

/// Local changes since launch (D-45): bumped by [`put`] (not by [`put_derived`]
/// or [`put_synced`]); the sync's background task runs 30 s after the last one.
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// When the last local change happened (ms since the Unix epoch).
static LAST_CHANGE_MS: AtomicI64 = AtomicI64::new(0);

#[cfg(test)]
thread_local! {
    /// Per test thread, so parallel tests don't see each other's changes.
    static TEST_CHANGES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

thread_local! {
    static TRIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` and forget everything it stored: to see what a change would do. It does not
/// count as a local change.
pub fn trial<T>(conn: &mut Connection, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            TRIAL.with(|t| t.set(false));
        }
    }
    let tx = conn.transaction().map_err(err)?;
    TRIAL.with(|t| t.set(true));
    let _off = Off;
    f(&tx)
    // `tx` is dropped here: rolled back.
}

/// Count a local change (a record written by this device), for the sync debounce.
pub fn note_change() {
    if TRIAL.with(|t| t.get()) {
        return;
    }
    CHANGES.fetch_add(1, Ordering::SeqCst);
    LAST_CHANGE_MS.store(now_ms(), Ordering::SeqCst);
    #[cfg(test)]
    TEST_CHANGES.with(|c| c.set(c.get() + 1));
}

/// The local change counter (in tests: this thread's).
pub fn change_count() -> u64 {
    #[cfg(test)]
    return TEST_CHANGES.with(|c| c.get());
    #[cfg(not(test))]
    CHANGES.load(Ordering::SeqCst)
}

/// When the last local change happened (0 = none since launch).
pub fn last_change_ms() -> i64 {
    LAST_CHANGE_MS.load(Ordering::SeqCst)
}

fn upsert<T: Record>(conn: &Connection, r: &T, condition: &str) -> Result<bool> {
    let json = serde_json::to_string(r).map_err(err)?;
    let sql = format!(
        "INSERT INTO records (kind, id, updated_at, deleted, sort_key, json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (kind, id) DO UPDATE SET
            updated_at = excluded.updated_at, deleted = excluded.deleted,
            sort_key = excluded.sort_key, json = excluded.json
         WHERE {condition}"
    );
    let n = conn
        .execute(&sql, params![T::KIND, r.id(), r.updated_at(), r.deleted(), r.sort_key(), json])
        .map_err(err)?;
    Ok(n > 0)
}

/// Insert or update a record. An existing record with a newer `updated_at` is kept
/// (newest wins, D-09); returns whether this one was written. A written record counts
/// as a local change (pushed by the next sync, [`change_count`]).
pub fn put<T: Record>(conn: &Connection, r: &T) -> Result<bool> {
    let written = upsert(conn, r, "excluded.updated_at >= records.updated_at")?;
    if written {
        note_change();
    }
    Ok(written)
}

/// Store a record that came from elsewhere (a WebDAV pull, a backup restore): the same
/// newest-wins upsert as [`put`], but not counted as a local change. A record with the same
/// `updated_at` but other content replaces the local one (so two devices converge on a
/// tie); an identical one is not rewritten. Returns whether it was written.
pub fn put_synced<T: Record>(conn: &Connection, r: &T) -> Result<bool> {
    upsert(
        conn,
        r,
        "excluded.updated_at > records.updated_at OR (excluded.updated_at = records.updated_at AND excluded.json <> records.json)",
    )
}

/// A stored row as it is: what the sync pushes and the backup exports.
#[derive(Clone, PartialEq, Debug)]
pub struct RawRecord {
    pub kind: String,
    pub id: String,
    pub updated_at: i64,
    pub deleted: bool,
    pub json: String,
}

/// Every row of every kind, tombstones included, by kind and id.
pub fn list_raw(conn: &Connection) -> Result<Vec<RawRecord>> {
    let mut stmt = conn
        .prepare("SELECT kind, id, updated_at, deleted, json FROM records ORDER BY kind, id")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(RawRecord { kind: r.get(0)?, id: r.get(1)?, updated_at: r.get(2)?, deleted: r.get(3)?, json: r.get(4)? })
        })
        .map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

/// Rewrite a record's derived data (D-33: the per-ride `analysis` backfill) without
/// bumping `updated_at`, so a sync does not see it as an edit. The row is only written
/// while its stored `updated_at` still equals `r.updated_at()` (a concurrent edit wins);
/// returns whether it was written.
pub fn put_derived<T: Record>(conn: &Connection, r: &T) -> Result<bool> {
    let json = serde_json::to_string(r).map_err(err)?;
    let n = conn
        .execute(
            "UPDATE records SET json = ?3, sort_key = ?4 WHERE kind = ?1 AND id = ?2 AND updated_at = ?5",
            params![T::KIND, r.id(), json, r.sort_key(), r.updated_at()],
        )
        .map_err(err)?;
    Ok(n > 0)
}

/// A record by id, tombstones included.
pub fn get<T: Record>(conn: &Connection, id: &str) -> Result<Option<T>> {
    let json: Option<String> = conn
        .query_row("SELECT json FROM records WHERE kind = ?1 AND id = ?2", params![T::KIND, id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    json.map(|j| serde_json::from_str(&j).map_err(err)).transpose()
}

/// Live records (no tombstones), newest `sort_key` first. Unreadable rows are skipped.
pub fn list<T: Record>(conn: &Connection) -> Result<Vec<T>> {
    let mut stmt = conn
        .prepare("SELECT json FROM records WHERE kind = ?1 AND deleted = 0 ORDER BY sort_key DESC, id DESC")
        .map_err(err)?;
    let rows = stmt.query_map([T::KIND], |r| r.get::<_, String>(0)).map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let json = row.map_err(err)?;
        match serde_json::from_str(&json) {
            Ok(v) => out.push(v),
            Err(e) => log::warn!("skipping unreadable {} record: {e}", T::KIND),
        }
    }
    Ok(out)
}

/// Every record of a kind, tombstones included, newest `sort_key` first. Unreadable rows
/// are skipped.
pub fn list_all<T: Record>(conn: &Connection) -> Result<Vec<T>> {
    let mut stmt = conn
        .prepare("SELECT json FROM records WHERE kind = ?1 ORDER BY sort_key DESC, id DESC")
        .map_err(err)?;
    let rows = stmt.query_map([T::KIND], |r| r.get::<_, String>(0)).map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let json = row.map_err(err)?;
        match serde_json::from_str(&json) {
            Ok(v) => out.push(v),
            Err(e) => log::warn!("skipping unreadable {} record: {e}", T::KIND),
        }
    }
    Ok(out)
}

/// Live records whose `sort_key` is in `lo..=hi`, ascending `sort_key`. Unreadable rows
/// are skipped. (Sessions use their day as `sort_key`: a date range.)
pub fn list_range<T: Record>(conn: &Connection, lo: i64, hi: i64) -> Result<Vec<T>> {
    let mut stmt = conn
        .prepare(
            "SELECT json FROM records WHERE kind = ?1 AND deleted = 0 AND sort_key BETWEEN ?2 AND ?3
             ORDER BY sort_key, id",
        )
        .map_err(err)?;
    let rows = stmt.query_map(params![T::KIND, lo, hi], |r| r.get::<_, String>(0)).map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let json = row.map_err(err)?;
        match serde_json::from_str(&json) {
            Ok(v) => out.push(v),
            Err(e) => log::warn!("skipping unreadable {} record: {e}", T::KIND),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Settings

/// Rider settings, one record (`settings/rider`). The optional fields came with the
/// Settings page; older records read them as `null`.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiderSettings {
    pub updated_at: i64,
    pub ftp_w: f64,
    pub weight_kg: f64,
    #[serde(default)]
    pub max_hr: Option<u16>,
    #[serde(default)]
    pub resting_hr: Option<u16>,
    #[serde(default)]
    pub birth_year: Option<u16>,
    /// Lactate threshold HR (D-33, hrTSS); `null` = 0.9 × max HR.
    #[serde(default)]
    pub lthr_bpm: Option<u16>,
    /// HR zone model (D-51); `null` = the defaults (%HRR).
    #[serde(default)]
    pub hr_zones: Option<velo_core::hr_zones::HrZones>,
}

impl Record for RiderSettings {
    const KIND: &'static str = "settings";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        "rider".into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        false
    }
}

impl Record for velo_core::threshold::Threshold {
    const KIND: &'static str = "threshold";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        i64::from(self.from.0)
    }
}

pub fn rider_settings(conn: &Connection) -> Result<Option<RiderSettings>> {
    get(conn, "rider")
}

/// A fresh `updatedAt` for an edit of `(kind, id)`: now, but always after the stored
/// row's (D-45), so an edit made after pulling a record stamped by a device whose
/// clock runs ahead still wins over it.
pub fn stamp(conn: &Connection, kind: &str, id: &str, now_ms: i64) -> i64 {
    let prev: Option<i64> = conn
        .query_row("SELECT updated_at FROM records WHERE kind = ?1 AND id = ?2", params![kind, id], |r| r.get(0))
        .ok();
    prev.map_or(now_ms, |p| now_ms.max(p + 1))
}

/// Store FTP and weight, keeping the other rider fields (test fixture: the app writes
/// the rider through `thresholds::apply_rider`).
#[cfg(test)]
pub fn save_rider_settings(conn: &Connection, ftp_w: f64, weight_kg: f64, now_ms: i64) -> Result<RiderSettings> {
    let now_ms = stamp(conn, "settings", "rider", now_ms);
    let s = match rider_settings(conn)? {
        Some(old) => RiderSettings { updated_at: now_ms, ftp_w, weight_kg, ..old },
        None => RiderSettings { updated_at: now_ms, ftp_w, weight_kg, max_hr: None, resting_hr: None, birth_year: None, lthr_bpm: None, hr_zones: None },
    };
    put(conn, &s)?;
    Ok(s)
}

/// Live record count per kind (Settings › Data).
pub fn record_counts(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn
        .prepare("SELECT kind, COUNT(*) FROM records WHERE deleted = 0 GROUP BY kind ORDER BY kind")
        .map_err(err)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

// ---------------------------------------------------------------------------
// Ride journal (crash recovery; local only)

/// What the recorder knows about the ride in progress.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalMeta {
    pub ride_id: String,
    /// Wall-clock start (ms since the Unix epoch).
    pub start_time_ms: i64,
    pub name: String,
    pub workout_name: Option<String>,
    pub ftp_w: f64,
    pub planned_tss: Option<f64>,
    /// Elapsed wall time so far, pauses included (s).
    pub duration_s: u32,
    /// What is needed to continue the ride. Missing in journals written before v0.1.7:
    /// those can only be saved or discarded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<ResumeInfo>,
    /// The library workout being ridden (`workout` record id), if any: its `lastRiddenAt`
    /// is set when the activity is saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workout_id: Option<String>,
    /// The planned session being ridden (`session` record id, D-35), if any: stored on
    /// the saved activity as `sessionId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// The workout a journaled ride plays.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RideSource {
    /// A ZWO workout (the XML as loaded).
    Zwo { xml: String },
    /// The open-ended free ride.
    FreeRide,
}

/// How to rebuild a journaled ride and where it stood at the last flush.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeInfo {
    pub source: RideSource,
    /// Length of the workout (s).
    pub workout_duration_s: f64,
    /// Engine state at the last flush (position, intensity, gear, moving/total time).
    pub at: Snapshot,
}

impl JournalMeta {
    /// The ride can be continued: it has resume data and was not at the very end.
    pub fn can_continue(&self) -> bool {
        self.resume
            .as_ref()
            .is_some_and(|r| r.at.elapsed_s.is_finite() && r.at.elapsed_s < r.workout_duration_s - 1.0)
    }
}

/// An unfinished ride found in the journal (`recovery_list`).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRide {
    pub ride_id: String,
    pub start_time_ms: i64,
    pub name: String,
    pub workout_name: Option<String>,
    pub ftp_w: f64,
    pub planned_tss: Option<f64>,
    pub duration_s: u32,
    /// Samples journaled = seconds of riding.
    pub moving_s: u32,
    /// "Continue ride" is offered (see [`JournalMeta::can_continue`]).
    pub can_continue: bool,
    /// Workout position at the last flush (s), when known.
    pub elapsed_s: Option<f64>,
}

impl PendingRide {
    pub fn new(meta: JournalMeta, moving_s: u32) -> Self {
        Self {
            can_continue: meta.can_continue(),
            elapsed_s: meta.resume.as_ref().map(|r| r.at.elapsed_s),
            ride_id: meta.ride_id,
            start_time_ms: meta.start_time_ms,
            name: meta.name,
            workout_name: meta.workout_name,
            ftp_w: meta.ftp_w,
            planned_tss: meta.planned_tss,
            duration_s: meta.duration_s,
            moving_s,
        }
    }
}

/// Write the metadata and append samples starting at index `first` (idempotent per index).
pub fn journal_write(conn: &mut Connection, meta: &JournalMeta, first: usize, samples: &[Sample], now_ms: i64) -> Result<()> {
    let tx = conn.transaction().map_err(err)?;
    tx.execute(
        "INSERT INTO ride_journal (ride_id, meta, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (ride_id) DO UPDATE SET meta = excluded.meta, updated_at = excluded.updated_at",
        params![meta.ride_id, serde_json::to_string(meta).map_err(err)?, now_ms],
    )
    .map_err(err)?;
    {
        let mut stmt = tx
            .prepare("INSERT OR REPLACE INTO ride_journal_samples (ride_id, idx, json) VALUES (?1, ?2, ?3)")
            .map_err(err)?;
        for (i, s) in samples.iter().enumerate() {
            stmt.execute(params![meta.ride_id, (first + i) as i64, serde_json::to_string(s).map_err(err)?])
                .map_err(err)?;
        }
    }
    tx.commit().map_err(err)
}

/// Unfinished rides, newest first.
pub fn journal_pending(conn: &Connection) -> Result<Vec<PendingRide>> {
    let mut stmt = conn
        .prepare(
            "SELECT j.meta, (SELECT COUNT(*) FROM ride_journal_samples s WHERE s.ride_id = j.ride_id)
             FROM ride_journal j ORDER BY j.updated_at DESC",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (json, n) = row.map_err(err)?;
        match serde_json::from_str::<JournalMeta>(&json) {
            Ok(meta) => out.push(PendingRide::new(meta, n as u32)),
            Err(e) => log::warn!("unreadable ride journal entry: {e}"),
        }
    }
    Ok(out)
}

pub fn journal_meta(conn: &Connection, ride_id: &str) -> Result<Option<JournalMeta>> {
    let json: Option<String> = conn
        .query_row("SELECT meta FROM ride_journal WHERE ride_id = ?1", [ride_id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    json.map(|j| serde_json::from_str(&j).map_err(err)).transpose()
}

/// The journaled samples of a ride, in order. Unreadable rows are skipped.
pub fn journal_samples(conn: &Connection, ride_id: &str) -> Result<Vec<Sample>> {
    let mut stmt = conn
        .prepare("SELECT json FROM ride_journal_samples WHERE ride_id = ?1 ORDER BY idx")
        .map_err(err)?;
    let rows = stmt.query_map([ride_id], |r| r.get::<_, String>(0)).map_err(err)?;
    Ok(rows.filter_map(|r| r.ok()).filter_map(|j| serde_json::from_str(&j).ok()).collect())
}

pub fn journal_clear(conn: &Connection, ride_id: &str) -> Result<()> {
    conn.execute("DELETE FROM ride_journal_samples WHERE ride_id = ?1", [ride_id]).map_err(err)?;
    conn.execute("DELETE FROM ride_journal WHERE ride_id = ?1", [ride_id]).map_err(err)?;
    Ok(())
}

/// Store a finished activity and drop its journal, atomically.
pub fn save_activity_and_clear_journal(conn: &mut Connection, a: &Activity, ride_id: &str) -> Result<()> {
    let tx = conn.transaction().map_err(err)?;
    put(&tx, a)?;
    journal_clear(&tx, ride_id)?;
    tx.commit().map_err(err)
}

// ---------------------------------------------------------------------------
// FIT files

/// `{data dir}/activities/{id}.fit`
pub fn fit_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("activities").join(format!("{id}.fit"))
}

/// Marks a FIT file that changed after it was written, until WebDAV has the new one.
fn changed_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("activities").join(format!("{id}.changed"))
}

pub fn mark_fit_changed(dir: &Path, id: &str) -> Result<()> {
    write_atomic(&changed_path(dir, id), b"")
}

pub fn fit_changed(dir: &Path, id: &str) -> bool {
    changed_path(dir, id).exists()
}

pub fn clear_fit_changed(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(changed_path(dir, id));
}

/// Write a file atomically (temp file + rename), creating the parent dir.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(err)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(err)?;
    std::fs::rename(&tmp, path).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{meta, sample, samples, TempDir};
    use velo_core::activity::{Source, Sport};

    #[test]
    fn a_ride_file_is_read_once_until_it_changes() {
        let db = crate::testutil::test_db();
        let ride = |id: &str, s: i64| crate::testutil::activity(id, Sport::IndoorCycling, Source::App, crate::testutil::NOW - s);
        assert!(db.ride_file("a").unwrap().is_none());
        crate::testutil::store_with_fit(&db, &ride("a", 0));
        let first = db.ride_file("a").unwrap().unwrap();
        assert!(Arc::ptr_eq(&first, &db.ride_file("a").unwrap().unwrap()));
        crate::testutil::store_with_fit(&db, &ride("a", 7000));
        let second = db.ride_file("a").unwrap().unwrap();
        assert_ne!(first.start_time_ms, second.start_time_ms);
        crate::testutil::store_with_fit(&db, &ride("b", 0));
        assert_eq!(db.ride_file("b").unwrap().unwrap().start_time_ms, first.start_time_ms);
        std::fs::remove_file(fit_path(db.dir(), "b")).unwrap();
        assert!(db.ride_file("b").unwrap().is_none());
        std::fs::write(fit_path(db.dir(), "a"), b"not a file").unwrap();
        assert!(db.ride_file("a").is_err());
    }

    fn resumable(ride_id: &str, elapsed_s: f64) -> JournalMeta {
        JournalMeta {
            resume: Some(ResumeInfo {
                source: RideSource::Zwo { xml: "<workout_file/>".into() },
                workout_duration_s: 600.0,
                at: Snapshot { elapsed_s, moving_s: 50.0, total_s: 60.0, intensity_pct: 97, gear: 12, virtual_shifting: false },
            }),
            ..meta(ride_id)
        }
    }

    fn activity(id: &str, start: i64, updated_at: i64) -> Activity {
        Activity { updated_at, ..crate::testutil::activity(id, Sport::IndoorCycling, Source::App, start) }
    }

    #[test]
    fn migrations_are_idempotent() {
        let mut c = open_in_memory().unwrap();
        let v: u32 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
        assert_eq!(migrate(&mut c).unwrap() as usize, MIGRATIONS.len());
        let tables: i64 = c
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tables, 3);
    }

    #[test]
    fn edits_after_a_record_from_a_clock_ahead_still_win() {
        let c = open_in_memory().unwrap();
        // Pulled from a device whose clock is ahead of ours.
        let ahead = RiderSettings { updated_at: 10_000, ..crate::testutil::rider(250.0) };
        assert!(put_synced(&c, &ahead).unwrap());
        assert_eq!(stamp(&c, "settings", "rider", 5_000), 10_001);
        assert_eq!(stamp(&c, "settings", "rider", 20_000), 20_000);
        assert_eq!(stamp(&c, "settings", "nothing", 5_000), 5_000);
        let s = save_rider_settings(&c, 260.0, 70.0, 5_000).unwrap();
        assert_eq!(s.updated_at, 10_001);
        assert_eq!(rider_settings(&c).unwrap().unwrap().ftp_w, 260.0, "the local edit is kept");
    }

    #[test]
    fn file_db_reopens() {
        let dir = TempDir::new();
        let path = dir.join("t.db");
        {
            let c = open(&path).unwrap();
            save_rider_settings(&c, 250.0, 70.0, 1).unwrap();
        }
        assert_eq!(rider_settings(&open(&path).unwrap()).unwrap().unwrap().ftp_w, 250.0);
    }

    #[test]
    fn upsert_get_list_tombstone() {
        let c = open_in_memory().unwrap();
        assert_eq!(get::<Activity>(&c, "a").unwrap(), None);
        let a = activity("a", 1000, 10);
        let b = activity("b", 3000, 10);
        let old = activity("c", 2000, 10);
        for x in [&a, &b, &old] {
            assert!(put(&c, x).unwrap());
        }
        let ids: Vec<_> = list::<Activity>(&c).unwrap().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, ["b", "c", "a"], "newest start first");

        // update
        let mut a2 = a.clone();
        a2.set_rpe(Some(6), 20).unwrap();
        assert!(put(&c, &a2).unwrap());
        assert_eq!(get::<Activity>(&c, "a").unwrap().unwrap().rpe, Some(6));
        // an older version does not overwrite (newest wins)
        assert!(!put(&c, &a).unwrap());
        assert_eq!(get::<Activity>(&c, "a").unwrap().unwrap().rpe, Some(6));

        // tombstone: hidden from the list, still readable
        let mut b2 = b.clone();
        b2.delete(30);
        assert!(put(&c, &b2).unwrap());
        let ids: Vec<_> = list::<Activity>(&c).unwrap().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, ["c", "a"]);
        assert!(get::<Activity>(&c, "b").unwrap().unwrap().deleted);
        // other kinds are separate
        assert!(rider_settings(&c).unwrap().is_none());
    }

    #[test]
    fn settings_round_trip() {
        let c = open_in_memory().unwrap();
        assert_eq!(rider_settings(&c).unwrap(), None);
        save_rider_settings(&c, 230.0, 72.5, 5).unwrap();
        save_rider_settings(&c, 240.0, 72.0, 6).unwrap();
        let s = rider_settings(&c).unwrap().unwrap();
        assert_eq!((s.ftp_w, s.weight_kg, s.updated_at), (240.0, 72.0, 6));
        assert!(list::<Activity>(&c).unwrap().is_empty());
        // FTP/weight saves keep the other rider fields
        put(&c, &RiderSettings { max_hr: Some(185), birth_year: Some(1980), updated_at: 7, ..s }).unwrap();
        let s = save_rider_settings(&c, 250.0, 71.0, 8).unwrap();
        assert_eq!((s.ftp_w, s.max_hr, s.resting_hr, s.birth_year), (250.0, Some(185), None, Some(1980)));
        assert_eq!(rider_settings(&c).unwrap().unwrap(), s);
    }

    #[test]
    fn derived_writes_keep_updated_at_and_yield_to_edits() {
        let c = open_in_memory().unwrap();
        let a = activity("a", 1000, 10);
        put(&c, &a).unwrap();
        let mut d = a.clone();
        d.analysis = None;
        assert!(put_derived(&c, &d).unwrap());
        let got = get::<Activity>(&c, "a").unwrap().unwrap();
        assert_eq!((got.updated_at, got.analysis), (10, None));
        // the record was edited meanwhile: the derived write is dropped
        let mut e = a.clone();
        e.set_rpe(Some(5), 20).unwrap();
        put(&c, &e).unwrap();
        assert!(!put_derived(&c, &d).unwrap());
        assert_eq!(get::<Activity>(&c, "a").unwrap().unwrap().rpe, Some(5));
        // unknown id: nothing written
        assert!(!put_derived(&c, &activity("zz", 1, 1)).unwrap());
        assert!(get::<Activity>(&c, "zz").unwrap().is_none());
    }

    #[test]
    fn synced_writes_are_not_local_changes() {
        let c = open_in_memory().unwrap();
        let before = change_count();
        let a = activity("a", 1000, 10);
        assert!(put_synced(&c, &a).unwrap());
        assert!(!put_synced(&c, &a).unwrap(), "identical: not rewritten");
        let mut older = a.clone();
        older.updated_at = 5;
        older.name = "Old".into();
        assert!(!put_synced(&c, &older).unwrap(), "older loses");
        let mut tie = a.clone();
        tie.name = "Tie".into();
        assert!(put_synced(&c, &tie).unwrap(), "same updatedAt, other content: taken");
        assert_eq!(change_count(), before, "put_synced does not count");
        let mut d = tie.clone();
        d.analysis = None;
        put_derived(&c, &d).unwrap();
        assert_eq!(change_count(), before, "put_derived does not count");
        let mut e = tie.clone();
        e.set_rpe(Some(4), 20).unwrap();
        put(&c, &e).unwrap();
        assert_eq!(change_count(), before + 1);
        assert!(!put(&c, &a).unwrap());
        assert_eq!(change_count(), before + 1, "a write that loses does not count");
        let raw = list_raw(&c).unwrap();
        assert_eq!((raw.len(), raw[0].kind.as_str(), raw[0].updated_at), (1, "activity", 20));
    }

    #[test]
    fn old_rider_record_reads_and_counts() {
        let c = open_in_memory().unwrap();
        c.execute(
            "INSERT INTO records (kind, id, updated_at, json) VALUES ('settings', 'rider', 1, ?1)",
            [r#"{"updatedAt":1,"ftpW":220.0,"weightKg":70.0}"#],
        )
        .unwrap();
        let s = rider_settings(&c).unwrap().unwrap();
        assert_eq!((s.ftp_w, s.max_hr, s.birth_year, s.lthr_bpm), (220.0, None, None, None));
        put(&c, &activity("a", 1, 1)).unwrap();
        let mut b = activity("b", 2, 1);
        b.delete(3);
        put(&c, &b).unwrap();
        assert_eq!(record_counts(&c).unwrap(), vec![("activity".to_string(), 1), ("settings".to_string(), 1)]);
    }

    #[test]
    fn journal_append_recover_clear() {
        let mut c = open_in_memory().unwrap();
        assert!(journal_pending(&c).unwrap().is_empty());
        let mut m = meta("r1");
        let s = samples(12);
        journal_write(&mut c, &m, 0, &s[..5], 1).unwrap();
        m.duration_s = 15;
        journal_write(&mut c, &m, 5, &s[5..], 2).unwrap();
        // re-flushing the same indexes is harmless
        journal_write(&mut c, &m, 5, &s[5..], 3).unwrap();
        journal_write(&mut c, &meta("r2"), 0, &s[..2], 0).unwrap();

        let p = journal_pending(&c).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].ride_id, "r1", "most recently written first");
        assert_eq!((p[0].duration_s, p[0].moving_s), (15, 12));
        assert_eq!(journal_meta(&c, "r1").unwrap().unwrap().duration_s, 15);
        assert_eq!(journal_samples(&c, "r1").unwrap(), s);

        journal_clear(&c, "r2").unwrap();
        assert_eq!(journal_pending(&c).unwrap().len(), 1);
        assert!(journal_samples(&c, "r2").unwrap().is_empty());
        assert_eq!(journal_meta(&c, "r2").unwrap(), None);

        let a = activity("a1", 1, 1);
        save_activity_and_clear_journal(&mut c, &a, "r1").unwrap();
        assert!(journal_pending(&c).unwrap().is_empty());
        assert_eq!(get::<Activity>(&c, "a1").unwrap(), Some(a));
    }

    #[test]
    fn pending_dto_is_flat_camel_case() {
        let p = PendingRide::new(meta("r"), 3);
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!(j["rideId"], "r");
        assert_eq!(j["movingS"], 3);
        assert_eq!(j["startTimeMs"], 1_800_000_000_000i64);
        assert_eq!(j["plannedTss"], 60.0);
        assert_eq!(j["canContinue"], false);
        assert_eq!(j["elapsedS"], serde_json::Value::Null);
        assert!(j.get("resume").is_none(), "no workout XML in the list");
        let j = serde_json::to_value(PendingRide::new(resumable("r", 120.5), 3)).unwrap();
        assert_eq!(j["canContinue"], true);
        assert_eq!(j["elapsedS"], 120.5);
    }

    #[test]
    fn journal_meta_round_trips_resume_data_and_reads_old_journals() {
        let mut c = open_in_memory().unwrap();
        let m = resumable("r1", 120.5);
        journal_write(&mut c, &m, 0, &[sample(120)], 1).unwrap();
        assert_eq!(journal_meta(&c, "r1").unwrap().unwrap(), m);
        let j = serde_json::to_value(&m).unwrap();
        assert_eq!(j["resume"]["source"], serde_json::json!({ "kind": "zwo", "xml": "<workout_file/>" }));
        assert_eq!(j["resume"]["at"]["intensityPct"], 97);
        let free = RideSource::FreeRide;
        assert_eq!(serde_json::to_value(&free).unwrap(), serde_json::json!({ "kind": "freeRide" }));

        // a journal written before resume data existed (v0.1.6)
        let old = r#"{"rideId":"old","startTimeMs":1,"name":"SST","workoutName":"SST","ftpW":250.0,"plannedTss":60.0,"durationS":90}"#;
        c.execute("INSERT INTO ride_journal (ride_id, meta, updated_at) VALUES ('old', ?1, 0)", [old]).unwrap();
        let o = journal_meta(&c, "old").unwrap().unwrap();
        assert_eq!((&o.resume, &o.workout_id, &o.session_id), (&None, &None, &None));
        assert!(!o.can_continue());
        assert!(serde_json::to_value(&o).unwrap().get("resume").is_none());
        let p = journal_pending(&c).unwrap();
        assert_eq!(p.len(), 2);
        assert!(!p.iter().find(|p| p.ride_id == "old").unwrap().can_continue);
        assert!(p.iter().find(|p| p.ride_id == "r1").unwrap().can_continue);
    }

    #[test]
    fn rides_at_their_end_cannot_continue() {
        assert!(resumable("r", 598.9).can_continue());
        assert!(!resumable("r", 599.0).can_continue());
        assert!(!resumable("r", 600.0).can_continue());
        assert!(!resumable("r", f64::NAN).can_continue());
    }
}
