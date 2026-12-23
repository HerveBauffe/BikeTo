//! Dated FTP / max HR / LTHR history (D-50): storage, migration, the rider fields derived
//! from it and the re-analysis of the activities a change actually touches.
//!
//! Pure rules (`value_at`, the impacted-activities diff) are in `velo_core::threshold`.
//! One `threshold/{id}` record per entry so devices merge per entry. The rider fields
//! `ftpW`, `maxHr`, `lthrBpm` stay (ERG, plans and the Garmin push read them) but are
//! always the history value **today**: every write goes through [`apply_rider`] or
//! [`save_entry`], which end with [`derive_rider`].

use crate::ride::Rides;
use crate::settings::{self, RiderInput};
use crate::storage::{self, Db, RiderSettings};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashSet;
use tauri::{AppHandle, Manager};
use crate::plan::blocking;
use velo_core::activity::{Activity, Source};
use velo_core::analytics::Day;
use velo_core::hr_zones::HrZones;
use velo_core::threshold::{Metric, Threshold, ThresholdSource, Thresholds, current_entry, impacted, missing_from_files, SEED_PREFIX};

type Result<T> = std::result::Result<T, String>;

/// Load the history and the rider's fallbacks.
pub fn snapshot(conn: &Connection) -> Thresholds {
    let entries = storage::list::<Threshold>(conn).unwrap_or_default();
    let r = storage::rider_settings(conn).ok().flatten();
    Thresholds {
        entries,
        fallback_ftp: r.map(|r| r.ftp_w),
        fallback_max_hr: r.and_then(|r| r.max_hr),
        fallback_lthr: r.and_then(|r| r.lthr_bpm),
        resting_hr: r.and_then(|r| r.resting_hr),
        birth_year: r.and_then(|r| r.birth_year),
        hr_zones: r.and_then(|r| r.hr_zones).unwrap_or_default(),
    }
}

fn today(now_ms: i64, tz: i32) -> Day {
    Day::of_ms(now_ms, tz)
}

fn metric_key(m: Metric) -> &'static str {
    match m {
        Metric::Ftp => "ftp",
        Metric::MaxHr => "maxHr",
        Metric::Lthr => "lthr",
    }
}

/// The record to store for "metric = value from `from`": an existing live entry (by `id`,
/// else the same metric and day) updated in place, else a new one. Returns it with a
/// fresh `updatedAt`. A date after today is refused (it would never reach the rider's
/// fields), and a Garmin value never replaces a non-Garmin entry of that day.
fn plan_entry(conn: &Connection, id: Option<&str>, metric: Metric, value: f64, from: Day, source: ThresholdSource, (now_ms, tz): (i64, i32)) -> Result<Threshold> {
    let value = metric.check(value)?;
    if from > today(now_ms, tz) {
        return Err("The date cannot be in the future".into());
    }
    let all = storage::list::<Threshold>(conn)?;
    let existing = all.iter().find(|e| Some(e.id.as_str()) == id).or_else(|| all.iter().find(|e| id.is_none() && e.metric == metric && e.from == from));
    if source == ThresholdSource::Garmin && existing.is_some_and(|e| e.source != ThresholdSource::Garmin) {
        return Err(format!("a {} entry already exists for that day", metric.label()));
    }
    let (id, prev) = match existing {
        Some(e) => (e.id.clone(), e.updated_at),
        None => (ulid::Ulid::generate().to_string(), 0),
    };
    Ok(Threshold { id, updated_at: now_ms.max(prev + 1), deleted: false, metric, value, from, source })
}

/// Rewrite the rider's `ftpW`, `maxHr` and `lthrBpm` to the history value today (only a
/// metric with entries; others keep their stored value), and hand FTP to the ride engine.
pub fn derive_rider(conn: &Connection, rides: &Rides, now_ms: i64, tz: i32) -> Result<Option<RiderSettings>> {
    let Some(r) = storage::rider_settings(conn)? else { return Ok(None) };
    let derived = derived(conn, r, today(now_ms, tz));
    let out = if derived != r {
        let s = RiderSettings { updated_at: storage::stamp(conn, "settings", "rider", now_ms), ..derived };
        storage::put(conn, &s)?;
        s
    } else {
        r
    };
    rides.set_rider(out.ftp_w, out.weight_kg);
    Ok(Some(out))
}

/// `r` with the history's values on `day`.
fn derived(conn: &Connection, r: RiderSettings, day: Day) -> RiderSettings {
    let th = snapshot(conn);
    let has = |m: Metric| th.entries.iter().any(|e| e.metric == m);
    RiderSettings {
        ftp_w: if has(Metric::Ftp) { th.ftp_at(day).unwrap_or(r.ftp_w) } else { r.ftp_w },
        max_hr: if has(Metric::MaxHr) { th.max_hr_at(day) } else { r.max_hr },
        lthr_bpm: if has(Metric::Lthr) { th.lthr_at(day) } else { r.lthr_bpm },
        ..r
    }
}

/// [`derive_rider`] at startup and after records came in (sync, restore): the rider and the
/// history are separate records, and one may have arrived without the other. Stored with
/// the same `updatedAt`: pushing it would have two devices overwrite each other's value
/// for as long as their histories differ.
pub fn refresh_rider(conn: &Connection, now_ms: i64, tz: i32) -> Result<Option<RiderSettings>> {
    let Some(r) = storage::rider_settings(conn)? else { return Ok(None) };
    let out = derived(conn, r, today(now_ms, tz));
    if out != r {
        storage::put_synced(conn, &out)?;
    }
    Ok(Some(out))
}

/// Ids of the live activities whose effective FTP or HR profile differs between two snapshots.
fn impacted_ids(conn: &Connection, before: &Thresholds, after: &Thresholds, tz: i32) -> Result<HashSet<String>> {
    let acts = storage::list::<Activity>(conn)?;
    Ok(impacted(&acts, before, after, tz).into_iter().map(|i| acts[i].id.clone()).collect())
}

/// Store the rider fields from the Settings page. Only an FTP, max HR or LTHR that differs
/// from the rider's current (today's) value, and from the history value at `from`, becomes
/// an entry dated `from` (`source`); untouched metrics never get one, so a back-dated save
/// of the FTP leaves the HR history alone. Everything is validated before anything is
/// written. Returns the stored rider and the activities to re-analyse.
pub fn apply_rider(conn: &Connection, rides: &Rides, input: RiderInput, from: Day, source: ThresholdSource, now_ms: i64, tz: i32) -> Result<(RiderSettings, HashSet<String>)> {
    input.validate(now_ms)?;
    let before = snapshot(conn);
    let prev = storage::rider_settings(conn)?;
    let current = |m: Metric| -> Option<f64> {
        match m {
            Metric::Ftp => prev.map(|r| r.ftp_w),
            Metric::MaxHr => prev.and_then(|r| r.max_hr).map(f64::from),
            Metric::Lthr => prev.and_then(|r| r.lthr_bpm).map(f64::from),
        }
    };
    let at_from = |m: Metric| -> Option<f64> {
        match m {
            Metric::Ftp => before.ftp_at(from),
            Metric::MaxHr => before.max_hr_at(from).map(f64::from),
            Metric::Lthr => before.lthr_at(from).map(f64::from),
        }
    };
    let wanted = [(Metric::Ftp, Some(input.ftp_w)), (Metric::MaxHr, input.max_hr.map(f64::from)), (Metric::Lthr, input.lthr_bpm.map(f64::from))];
    let mut planned = Vec::new();
    for (metric, new) in wanted {
        let Some(v) = new else { continue };
        let same = |o: Option<f64>| o.is_some_and(|o| (o - v).abs() < 0.5);
        if same(current(metric)) || same(at_from(metric)) {
            continue;
        }
        planned.push(plan_entry(conn, None, metric, v, from, source, (now_ms, tz))?);
    }
    settings::set_rider(conn, rides, input, now_ms)?;
    for e in &planned {
        storage::put(conn, e)?;
    }
    let rider = derive_rider(conn, rides, now_ms, tz)?.ok_or("no rider settings")?;
    let ids = impacted_ids(conn, &before, &snapshot(conn), tz)?;
    Ok((rider, ids))
}

// ---------------------------------------------------------------------------
// Migration

/// One-off, idempotent: when no `threshold` record exists (tombstones count), seed the
/// history. FTP from the App rides' stored snapshots in date order (one entry per change),
/// then the current rider FTP when it differs, dated today (or at the earliest activity
/// day when there were no App rides); max HR and LTHR from the rider, dated at the
/// earliest activity day. Imports' `ftpW` is never used (it held a bogus 50 W). The ids are
/// deterministic (`seed-{metric}-{day}`), so two devices that seed independently merge
/// into one history on sync instead of duplicating it.
pub fn migrate(db: &Db, now_ms: i64, tz: i32) -> usize {
    let conn = db.conn();
    match storage::list_all::<Threshold>(&conn) {
        Ok(v) if v.is_empty() => {}
        _ => return 0,
    }
    let Ok(Some(rider)) = storage::rider_settings(&conn) else { return 0 };
    let mut acts = storage::list::<Activity>(&conn).unwrap_or_default();
    acts.sort_by_key(|a| a.start_time);
    let earliest = acts.first().map_or(today(now_ms, tz), |a| Day::of_ms(a.start_time, tz));
    let mut entries: Vec<(Metric, f64, Day)> = Vec::new();
    for a in acts.iter().filter(|a| a.source == Source::App) {
        if let Some(f) = a.ftp_w.filter(|f| f.is_finite() && (50.0..=600.0).contains(f))
            && entries.last().is_none_or(|e| (e.1 - f).abs() > 0.5)
        {
            entries.push((Metric::Ftp, f, Day::of_ms(a.start_time, tz)));
        }
    }
    if entries.last().is_none_or(|e| (e.1 - rider.ftp_w).abs() > 0.5) {
        let from = if entries.is_empty() { earliest } else { today(now_ms, tz) };
        entries.push((Metric::Ftp, rider.ftp_w, from));
    }
    if let Some(h) = rider.max_hr {
        entries.push((Metric::MaxHr, f64::from(h), earliest));
    }
    if let Some(h) = rider.lthr_bpm {
        entries.push((Metric::Lthr, f64::from(h), earliest));
    }
    let mut n = 0;
    for (i, (metric, value, from)) in entries.into_iter().enumerate() {
        let e = Threshold { id: format!("{SEED_PREFIX}{}-{from}", metric_key(metric)), updated_at: now_ms + i as i64, deleted: false, metric, value, from, source: ThresholdSource::Manual };
        match storage::put(&conn, &e) {
            Ok(_) => n += 1,
            Err(err) => log::warn!("threshold migration: {err}"),
        }
    }
    if n > 0 {
        log::info!("threshold history seeded with {n} entries");
    }
    n
}

/// Date the past FTP, max HR and LTHR from the values in Garmin's cycling files (running has
/// its own on the watch), before the first entry of the history (D-51). An entry the rider
/// deleted does not come back. Returns how many were added and the activities to re-analyse.
pub fn fill_from_files(db: &Db, rides: &Rides, now_ms: i64, tz: i32) -> Result<(usize, HashSet<String>)> {
    crate::analytics::backfill(db, now_ms); // files analysed before their values were read
    let conn = db.conn();
    let mut acts = storage::list::<Activity>(&conn)?;
    acts.retain(|a| a.source != Source::App && a.sport.is_cycling());
    acts.sort_by_key(|a| a.start_time);
    let files: Vec<_> = acts.iter().filter_map(|a| Some((Day::of_ms(a.start_time, tz), a.analysis.as_ref()?.rider))).collect();
    let before = snapshot(&conn);
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for (metric, value, from) in missing_from_files(&before.entries, &files) {
        // the same id on every device, so that two imports merge
        let id = format!("garmin-{}-{from}", metric_key(metric));
        if storage::get::<Threshold>(&tx, &id)?.is_some() {
            continue;
        }
        storage::put(&tx, &Threshold { id, updated_at: now_ms, deleted: false, metric, value, from, source: ThresholdSource::Garmin })?;
        n += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok((0, HashSet::new()));
    }
    derive_rider(&conn, rides, now_ms, tz)?;
    let ids = impacted_ids(&conn, &before, &snapshot(&conn), tz)?;
    // Years of rides take a while: marked, those left when the app closes are done at the
    // next start.
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for id in ids.iter().filter(|id| storage::fit_path(db.dir(), id).exists()) {
        if let Some(mut a) = storage::get::<Activity>(&tx, id)?
            && let Some(x) = a.analysis.as_mut()
        {
            x.version = crate::analytics::TO_REDO;
            storage::put_derived(&tx, &a)?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((n, ids))
}

// ---------------------------------------------------------------------------
// Commands

/// A live entry as the UI lists it: `current` marks the one the analysis reads today (the
/// same rule as `value_at`, so the "current" tag cannot drift from Rust).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdView {
    #[serde(flatten)]
    pub entry: Threshold,
    pub current: bool,
}

pub fn list_view(conn: &Connection, today: Day) -> Result<Vec<ThresholdView>> {
    let entries = storage::list::<Threshold>(conn)?;
    let current: Vec<String> =
        [Metric::Ftp, Metric::MaxHr, Metric::Lthr].into_iter().filter_map(|m| current_entry(&entries, m, today).map(|e| e.id.clone())).collect();
    Ok(entries.into_iter().map(|e| ThresholdView { current: current.contains(&e.id), entry: e }).collect())
}

/// Live entries, newest `from` first.
#[tauri::command]
pub async fn thresholds_list(app: AppHandle, tz_offset_min: Option<i32>) -> Result<Vec<ThresholdView>> {
    blocking(app, move |db| {
        let tz = crate::wear::tz(tz_offset_min);
        list_view(&db.conn(), today(storage::now_ms(), tz))
    })
    .await
}

/// What saving would re-analyse: the number of activities and the earliest of their days.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub count: usize,
    pub since: Option<Day>,
}

fn preview_of(conn: &Connection, after_entries: Vec<Threshold>, tz: i32) -> Result<Preview> {
    let before = snapshot(conn);
    let after = Thresholds { entries: after_entries, ..before.clone() };
    let acts = storage::list::<Activity>(conn)?;
    let hit = impacted(&acts, &before, &after, tz);
    Ok(Preview { count: hit.len(), since: hit.iter().map(|&i| Day::of_ms(acts[i].start_time, tz)).min() })
}

/// How many activities "metric = value from `from`" (optionally editing entry `id`) would re-analyse.
pub fn preview_entry(conn: &Connection, id: Option<&str>, metric: Metric, value: f64, from: Day, now_ms: i64, tz: i32) -> Result<Preview> {
    let e = plan_entry(conn, id, metric, value, from, ThresholdSource::Manual, (now_ms, tz))?;
    let mut entries = storage::list::<Threshold>(conn)?;
    entries.retain(|x| x.id != e.id);
    entries.push(e);
    preview_of(conn, entries, tz)
}

#[tauri::command]
pub async fn threshold_preview(app: AppHandle, id: Option<String>, metric: Metric, value: f64, from: Day, tz_offset_min: Option<i32>) -> Result<Preview> {
    blocking(app, move |db| preview_entry(&db.conn(), id.as_deref(), metric, value, from, storage::now_ms(), crate::wear::tz(tz_offset_min))).await
}

/// An entry to add (no `id`, or an unknown one) or edit (`id`).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    #[serde(default)]
    pub id: Option<String>,
    pub metric: Metric,
    pub value: f64,
    pub from: Day,
    #[serde(default)]
    pub source: Option<ThresholdSource>,
}

impl EntryInput {
    pub fn new(metric: Metric, value: f64, from: Day, source: ThresholdSource) -> Self {
        EntryInput { id: None, metric, value, from, source: Some(source) }
    }
}

/// Save (add or edit) an entry, re-derive the rider fields and return the activities to re-analyse.
pub fn save_entry(db: &Db, rides: &Rides, e: EntryInput, now_ms: i64, tz: i32) -> Result<(Threshold, HashSet<String>)> {
    let conn = db.conn();
    let before = snapshot(&conn);
    let e = plan_entry(&conn, e.id.as_deref(), e.metric, e.value, e.from, e.source.unwrap_or(ThresholdSource::Manual), (now_ms, tz))?;
    storage::put(&conn, &e)?;
    derive_rider(&conn, rides, now_ms, tz)?;
    let ids = impacted_ids(&conn, &before, &snapshot(&conn), tz)?;
    Ok((e, ids))
}

#[tauri::command]
pub async fn threshold_save(app: AppHandle, entry: EntryInput, tz_offset_min: Option<i32>) -> Result<Threshold> {
    let handle = app.clone();
    blocking(app, move |db| {
        let rides = handle.state::<Rides>();
        let tz = crate::wear::tz(tz_offset_min);
        let (e, ids) = save_entry(db, &rides, entry, storage::now_ms(), tz)?;
        crate::analytics::reanalyze_in_background(&handle, ids);
        Ok(e)
    })
    .await
}

/// Delete an entry (tombstone), re-derive the rider fields and re-analyse what it touches.
pub fn delete_entry(db: &Db, rides: &Rides, id: &str, now_ms: i64, tz: i32) -> Result<HashSet<String>> {
    let conn = db.conn();
    let before = snapshot(&conn);
    let mut e = storage::get::<Threshold>(&conn, id)?.ok_or("no such entry")?;
    e.deleted = true;
    e.updated_at = storage::stamp(&conn, "threshold", id, now_ms);
    storage::put(&conn, &e)?;
    derive_rider(&conn, rides, now_ms, tz)?;
    impacted_ids(&conn, &before, &snapshot(&conn), tz)
}

#[tauri::command]
pub async fn threshold_delete(app: AppHandle, id: String, tz_offset_min: Option<i32>) -> Result<()> {
    let handle = app.clone();
    blocking(app, move |db| {
        let rides = handle.state::<Rides>();
        let tz = crate::wear::tz(tz_offset_min);
        let ids = delete_entry(db, &rides, &id, storage::now_ms(), tz)?;
        crate::analytics::reanalyze_in_background(&handle, ids);
        Ok(())
    })
    .await
}

/// What the HR zone model saving would re-analyse (every activity with heart rate).
pub fn hr_zones_impact(conn: &Connection, zones: Option<HrZones>, tz: i32) -> Result<Preview> {
    if let Some(z) = &zones {
        z.validate()?;
    }
    let before = snapshot(conn);
    let after = Thresholds { hr_zones: zones.unwrap_or_default(), ..before.clone() };
    let acts = storage::list::<Activity>(conn)?;
    let hit = impacted(&acts, &before, &after, tz);
    Ok(Preview { count: hit.len(), since: hit.iter().map(|&i| Day::of_ms(acts[i].start_time, tz)).min() })
}

#[tauri::command]
pub async fn hr_zones_preview(app: AppHandle, zones: Option<HrZones>, tz_offset_min: Option<i32>) -> Result<Preview> {
    blocking(app, move |db| hr_zones_impact(&db.conn(), zones, crate::wear::tz(tz_offset_min))).await
}

/// Store the HR zone model (`None` = the defaults, %HRR) and re-analyse every activity with
/// heart-rate data: the zones are not dated, so a change re-bins them all (D-51).
pub fn set_hr_zones(conn: &Connection, zones: Option<HrZones>, now_ms: i64, tz: i32) -> Result<(RiderSettings, HashSet<String>)> {
    if let Some(z) = &zones {
        z.validate()?;
    }
    let zones = zones.filter(|z| *z != HrZones::default());
    let r = storage::rider_settings(conn)?.ok_or("Set your FTP and weight first")?;
    let before = snapshot(conn);
    let s = RiderSettings { updated_at: storage::stamp(conn, "settings", "rider", now_ms), hr_zones: zones, ..r };
    storage::put(conn, &s)?;
    let ids = impacted_ids(conn, &before, &snapshot(conn), tz)?;
    Ok((s, ids))
}

#[tauri::command]
pub async fn hr_zones_set(app: AppHandle, zones: Option<HrZones>, tz_offset_min: Option<i32>) -> Result<RiderSettings> {
    let handle = app.clone();
    blocking(app, move |db| {
        let tz = crate::wear::tz(tz_offset_min);
        let (s, ids) = set_hr_zones(&db.conn(), zones, storage::now_ms(), tz)?;
        crate::analytics::reanalyze_in_background(&handle, ids);
        Ok(s)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn past_values_come_from_the_garmin_files() {
        use velo_core::analytics::{RiderThen, ANALYSIS_VERSION};
        let db = crate::testutil::test_db();
        storage::save_rider_settings(&db.conn(), 250.0, 70.0, 1).unwrap();
        let ride = |id: &str, source, days: i64, ftp: f64| {
            let mut a = crate::testutil::activity(id, velo_core::activity::Sport::Cycling, source, crate::testutil::NOW - days * crate::testutil::DAY_MS);
            a.analysis.as_mut().unwrap().rider = RiderThen { ftp_w: Some(ftp), ..Default::default() };
            assert_eq!(a.analysis.as_ref().unwrap().version, ANALYSIS_VERSION);
            storage::put(&db.conn(), &a).unwrap();
        };
        ride("old", Source::Garmin, 400, 200.0);
        ride("own", Source::App, 300, 111.0);
        ride("mid", Source::Garmin, 200, 230.0);
        ride("new", Source::Garmin, 5, 240.0);
        crate::testutil::store_with_fit(&db, &crate::testutil::stored(&db, "old"));
        let today = Day::of_ms(crate::testutil::NOW, 60);
        storage::put(&db.conn(), &crate::testutil::ftp_entry("typed", 250.0, today.shift(-10))).unwrap();
        let rides = Rides::default();
        let fill = || fill_from_files(&db, &rides, crate::testutil::NOW, 60).unwrap();

        let (n, ids) = fill();
        assert_eq!((n, ids), (2, ["old", "own", "mid"].map(String::from).into()));
        let th = snapshot(&db.conn());
        assert_eq!([400, 201, 200, 11, 5].map(|d| th.ftp_at(today.shift(-d)).unwrap()), [200.0, 200.0, 230.0, 230.0, 250.0]);
        assert_eq!(storage::rider_settings(&db.conn()).unwrap().unwrap().ftp_w, 250.0, "today's FTP stays");
        // the app closed before the re-analysis: the next start does it, and syncs it
        let was = crate::testutil::stored(&db, "old");
        assert_eq!(was.ftp_w, Some(250.0));
        assert_eq!(crate::analytics::backfill(&db, crate::testutil::NOW), 1);
        let redone = crate::testutil::stored(&db, "old");
        assert_eq!(redone.ftp_w, Some(200.0));
        assert!(redone.updated_at > was.updated_at);
        assert_eq!(crate::analytics::backfill(&db, crate::testutil::NOW), 0);
        assert_eq!(fill().0, 0, "once");
        // deleted by the rider: it stays deleted
        let entries = storage::list::<Threshold>(&db.conn()).unwrap();
        for e in entries.iter().filter(|e| e.source == ThresholdSource::Garmin) {
            delete_entry(&db, &rides, &e.id, crate::testutil::NOW, 60).unwrap();
        }
        assert_eq!(fill().0, 0);
    }
}
