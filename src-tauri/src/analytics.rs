//! Analytics commands (D-33): the dashboard, the per-activity analysis, FIT
//! import and goals.
//!
//! All the math lives in `velo_core::analytics`; this module loads records, calls it and
//! returns plain structs. The heavy commands (decoding FIT files) run on a blocking
//! thread and only hold the database lock for the reads and writes themselves.
//!
//! - **Backfill**: once per launch, lazily on the first dashboard/analysis call, every
//!   activity without an `analysis` (or with an older `ANALYSIS_VERSION`) that has a FIT
//!   file gets it, written with [`storage::put_derived`] (keeps `updatedAt`).
//! - **Import**: decode → dedupe (same sport family, start within ±[`DUPLICATE_WINDOW_MS`])
//!   → FTP per D-33 → `Activity::from_samples` → the original bytes as `activities/{id}.fit`.

use crate::settings;
use crate::storage::{self, Db};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use velo_core::activity::{Activity, NewActivity, Source, Sport};
use velo_core::analytics::fit_import::{self, Decoded};
use velo_core::analytics::efforts::{self, Efforts};
use velo_core::analytics::workout_fit::{fit_workout, WorkoutFit};
use velo_core::analytics::{
    self as an, ANALYSIS_VERSION, Dashboard, Day, Fitness, Goals, HrProfile,
    RideAnalysis,
};
use velo_core::plan::PlannedSession;

/// Two activities of the same sport family starting this close are the same one.
pub const DUPLICATE_WINDOW_MS: i64 = 120_000;

/// Managed state: whether this launch's backfill ran (the mutex also makes a second
/// caller wait for a backfill in progress).
#[derive(Default)]
pub struct Backfill(Mutex<bool>);

/// Run the backfill once per launch.
pub(crate) fn ensure_backfill(app: &AppHandle) {
    let state = app.state::<Backfill>();
    let mut done = state.0.lock().unwrap_or_else(|e| e.into_inner());
    if !*done {
        let n = backfill(&app.state::<Db>(), storage::now_ms());
        if n > 0 {
            log::info!("analysis backfill: {n} activities updated");
        }
        *done = true;
    }
}

/// The `analysis.version` of a ride whose FTP or HR values changed and that is still to be
/// re-analysed (and then synced, unlike a newer analysis version).
pub const TO_REDO: u32 = 0;

/// The activity needs (re)analysis.
pub fn stale(a: &Activity) -> bool {
    a.analysis.as_ref().is_none_or(|x| x.version < ANALYSIS_VERSION || x.fields < ANALYSIS_VERSION)
}

/// Which activities [`reanalyze`] touches.
#[derive(Clone, PartialEq, Debug)]
pub enum Scope {
    /// Missing or outdated analysis (startup backfill).
    Stale,
    /// Of these activities, those whose analysis is missing or outdated (a sync brought them).
    StaleOf(std::collections::BTreeSet<String>),
    /// Exactly these activities (their effective FTP or HR profile changed, D-50).
    Ids(std::collections::HashSet<String>),
}

/// Re-analyse the activities of `scope`, each with the FTP and HR profile of its start
/// day (`thresholds`, D-50). An activity with a FIT file is re-analysed from its samples;
/// one without (a synced record) only gets its `ftpW`, `if` and `tss` re-derived from its
/// stored NP. `touch` stamps `updatedAt` (settings repairs, so sync pushes them);
/// otherwise the write keeps it. The write re-reads the record and copies only the
/// analysis-derived fields onto it ([`write_analysis`]). Failures are logged and skipped.
/// Returns the number updated.
pub fn reanalyze(db: &Db, now_ms: i64, scope: Scope, touch: bool, tz: i32) -> usize {
    reanalyze_while(db, now_ms, scope, touch, tz, &|| true)
}

/// [`reanalyze`], asking `go` before each activity: what is left when it says no waits for the
/// next start.
fn reanalyze_while(db: &Db, now_ms: i64, scope: Scope, touch: bool, tz: i32, go: &dyn Fn() -> bool) -> usize {
    let (acts, th) = {
        let conn = db.conn();
        match storage::list::<Activity>(&conn) {
            Ok(a) => (a, crate::thresholds::snapshot(&conn)),
            Err(e) => {
                log::warn!("analysis backfill: cannot list activities: {e}");
                return 0;
            }
        }
    };
    let mut n = 0;
    for a in acts.iter().filter(|a| match &scope {
        Scope::Stale => stale(a),
        Scope::StaleOf(ids) => stale(a) && ids.contains(&a.id),
        Scope::Ids(ids) => ids.contains(&a.id),
    }) {
        if !go() {
            break;
        }
        let path = storage::fit_path(db.dir(), &a.id);
        let mut fresh = a.clone();
        let (ftp, hr) = th.for_activity(a, tz);
        if path.exists() {
            let decoded = match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| fit_import::decode(&b).map_err(|e| e.to_string())) {
                Ok(d) => d,
                Err(e) => {
                    log::warn!("analysis backfill: activity {}: {e}", a.id);
                    continue;
                }
            };
            fresh.reanalyze(&decoded.samples, ftp, hr);
            fresh.set_file_values(&decoded);
        } else if !(matches!(scope, Scope::Ids(_)) && a.avg_power_w.is_some() && fresh.rederive_load(ftp)) {
            continue; // nothing to rebuild from
        }
        warn_if_inflated(&fresh);
        let touch = touch || a.analysis.as_ref().is_some_and(|x| x.version == TO_REDO);
        match write_analysis(db, &fresh, now_ms, touch) {
            Ok(true) => n += 1,
            Ok(false) => log::info!("analysis backfill: activity {} is gone, skipped", a.id),
            Err(e) => log::warn!("analysis backfill: activity {}: {e}", a.id),
        }
    }
    n
}

/// Write a re-analysis without clobbering an edit made while it ran: in one transaction,
/// re-read the stored record, copy only the analysis-derived fields of `fresh` onto it and
/// store it, stamping `updatedAt` after the stored one when `touch` (else it is kept).
/// Returns `false` when the record is gone.
fn write_analysis(db: &Db, fresh: &Activity, now_ms: i64, touch: bool) -> Result<bool, String> {
    let conn = db.conn();
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let Some(mut cur) = storage::get::<Activity>(&tx, &fresh.id)?.filter(|c| !c.deleted) else { return Ok(false) };
    cur.take_analysis_of(fresh);
    if touch {
        cur.updated_at = storage::stamp(&tx, "activity", &cur.id, now_ms);
        storage::put(&tx, &cur)?;
    } else {
        storage::put_derived(&tx, &cur)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(true)
}

/// Sanity guard: a cycling activity over 20 min with IF > 1.5 points at a wrong FTP.
fn warn_if_inflated(a: &Activity) {
    if is_cycling(a.sport) && a.moving_s > 1200 && a.intensity_factor.is_some_and(|i| i > 1.5) {
        log::warn!("activity {}: IF {:.2} with FTP {:?} W looks wrong", a.id, a.intensity_factor.unwrap_or(0.0), a.ftp_w);
    }
}

/// Startup backfill (see [`reanalyze`]).
pub fn backfill(db: &Db, now_ms: i64) -> usize {
    // One at a time: a second one would read the same files again, then finds nothing left.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    reanalyze(db, now_ms, Scope::Stale, false, crate::wear::tz(None))
}

/// The rides a sync brought, and only those: the others are the start's ([`ensure_backfill`]),
/// which may be reading them right now.
pub fn analyse_pulled(db: &Db, now_ms: i64, ids: std::collections::BTreeSet<String>, go: &dyn Fn() -> bool) -> usize {
    if ids.is_empty() {
        return 0;
    }
    reanalyze_while(db, now_ms, Scope::StaleOf(ids), false, crate::wear::tz(None), go)
}

/// After a threshold change: re-analyse the impacted activities in the background and
/// tell the UI.
pub fn reanalyze_in_background(app: &AppHandle, ids: std::collections::HashSet<String>) {
    if ids.is_empty() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let n = reanalyze(&app.state::<Db>(), storage::now_ms(), Scope::Ids(ids), true, crate::wear::tz(None));
        if n > 0 {
            log::info!("re-analysed {n} activities after a threshold change");
            storage::note_change();
            let _ = tauri::Emitter::emit(&app, "analytics:changed", n);
        }
    });
}

/// Run `f` on a blocking thread (FIT decoding must not stall the UI thread).
pub(crate) async fn blocking<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app)).await.map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Dashboard

/// The goals: the stored record, else a weekly time goal from the training profile's
/// weekly hours (D-68), else none.
fn effective_goals(conn: &rusqlite::Connection) -> storage::Result<Goals> {
    if let Some(g) = settings::goals(conn)? {
        return Ok(g);
    }
    Ok(Goals { weekly_hours: settings::training(conn)?.map(|t| t.profile.weekly_hours), ..Goals::default() })
}

/// `analytics_dashboard` result: velo-core's [`Dashboard`] plus the plan additions
///: the fitness projection with the planned load and
/// the active plan's weekly TSS targets over the displayed weeks.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardView {
    #[serde(flatten)]
    pub base: Dashboard,
    /// Today, then each day up to 6 weeks ahead or the active plan's end; empty without
    /// an active plan.
    pub projection: Vec<Fitness>,
    pub planned_weeks: Vec<crate::plan::PlannedWeekTss>,
    /// Watts for a given heart rate over the last year.
    pub aerobic: Option<an::aerobic::Aerobic>,
    /// Best power once tired, over the last year.
    pub fatigue: Option<an::Fatigue>,
    /// The years with power, newest first.
    pub curve_years: Vec<i32>,
}

pub fn dashboard_for(db: &Db, now_ms: i64, tz_offset_min: i32, range_days: u32) -> Result<DashboardView, String> {
    let conn = db.conn();
    let acts = storage::list::<Activity>(&conn)?;
    let goals = effective_goals(&conn)?;
    let th = crate::thresholds::snapshot(&conn);
    drop(conn);
    let today = Day::of_ms(now_ms, tz_offset_min);
    let base = an::dashboard(&acts, &goals, tz_offset_min, today, range_days);
    let (projection, planned_weeks) = crate::plan::dashboard_extras(&db.conn(), &base, &acts, tz_offset_min)?;
    let aerobic = th.hr_profile_at(today).and_then(|hr| an::aerobic::trend(&acts, tz_offset_min, today, &hr));
    let fatigue = an::fatigue(&acts, today.shift(-364).start_ms(tz_offset_min));
    let mut curve_years: Vec<i32> = acts
        .iter()
        .filter(|a| !a.deleted && a.sport.is_cycling() && a.avg_power_w.is_some())
        .map(|a| Day::of_ms(a.start_time, tz_offset_min).year())
        .collect();
    curve_years.sort_unstable_by(|a, b| b.cmp(a));
    curve_years.dedup();
    Ok(DashboardView { base, projection, planned_weeks, aerobic, fatigue, curve_years })
}

/// Everything the Dashboard screen shows. `tz_offset_min` = minutes EAST of UTC
/// (`-new Date().getTimezoneOffset()`).
#[tauri::command]
pub async fn analytics_dashboard(app: AppHandle, tz_offset_min: i32, range_days: u32) -> Result<DashboardView, String> {
    crate::wear::note_tz(tz_offset_min);
    blocking(app, move |app| {
        ensure_backfill(app);
        dashboard_for(&app.state::<Db>(), storage::now_ms(), tz_offset_min, range_days)
    })
    .await
}

/// The Stats view's weekly, monthly and yearly totals (D-58).
#[tauri::command]
pub async fn analytics_stats(app: AppHandle, filter: an::SportFilter, tz_offset_min: i32) -> Result<an::Stats, String> {
    blocking(app, move |app| {
        ensure_backfill(app);
        let acts = storage::list::<Activity>(&app.state::<Db>().conn())?;
        Ok(an::stats(&acts, filter, tz_offset_min, Day::of_ms(storage::now_ms(), tz_offset_min)))
    })
    .await
}

// ---------------------------------------------------------------------------
// Activity analysis

/// `activity_analysis` result: the stored analysis and the 1 Hz series from the FIT.
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityAnalysis {
    pub analysis: Option<RideAnalysis>,
    pub power: Vec<Option<f64>>,
    pub hr: Vec<Option<u8>>,
    pub cadence: Vec<Option<f64>>,
    /// The rider's weight that day: the file's, else that of the nearest ride with one.
    pub weight_kg: Option<f64>,
}

/// How far (ms) another ride's weight still stands for this one's.
const WEIGHT_WINDOW_MS: i64 = 60 * 86_400_000;

fn weight_at(conn: &rusqlite::Connection, a: &Activity) -> Result<Option<f64>, String> {
    let of = |a: &Activity| a.analysis.as_ref().and_then(|x| x.rider.weight_kg);
    if let Some(w) = of(a) {
        return Ok(Some(w));
    }
    let near = storage::list::<Activity>(conn)?.into_iter().filter_map(|x| Some(((x.start_time - a.start_time).abs(), of(&x)?)));
    Ok(near.filter(|x| x.0 <= WEIGHT_WINDOW_MS).min_by_key(|x| x.0).map(|x| x.1))
}

pub fn activity_analysis_for(db: &Db, id: &str) -> Result<ActivityAnalysis, String> {
    let (a, weight_kg) = {
        let conn = db.conn();
        let a = storage::get::<Activity>(&conn, id)?.filter(|a| !a.deleted).ok_or("Activity not found")?;
        let w = weight_at(&conn, &a)?;
        (a, w)
    };
    let mut out = ActivityAnalysis { analysis: a.analysis, weight_kg, ..Default::default() };
    let path = storage::fit_path(db.dir(), id);
    if !path.exists() {
        return Ok(out); // e.g. an activity synced without its file
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the FIT file: {e}"))?;
    let d = fit_import::decode(&bytes).map_err(|e| e.to_string())?;
    out.power = d.samples.iter().map(|s| s.power_w).collect();
    out.hr = d.samples.iter().map(|s| s.hr_bpm).collect();
    out.cadence = d.samples.iter().map(|s| s.cadence_rpm).collect();
    Ok(out)
}

#[tauri::command]
pub async fn activity_analysis(app: AppHandle, id: String, tz_offset_min: Option<i32>) -> Result<ActivityAnalysis, String> {
    crate::wear::tz(tz_offset_min);
    blocking(app, move |app| {
        ensure_backfill(app);
        activity_analysis_for(&app.state::<Db>(), &id)
    })
    .await
}

/// Steps of a ride's small profile in the Calendar.
const PROFILE_STEPS: usize = 80;

/// The small profiles of rides, by activity id, read from their FIT files. A ride without a file
/// or anything to draw is left out, and so are the other sports.
pub fn ride_profiles_for(db: &Db, ids: &[String], tz: i32) -> Result<HashMap<String, an::RideProfile>, String> {
    let (acts, th) = {
        let conn = db.conn();
        let mut acts = Vec::new();
        for id in ids {
            acts.extend(storage::get::<Activity>(&conn, id)?.filter(|a| !a.deleted && a.sport.is_cycling()));
        }
        (acts, crate::thresholds::snapshot(&conn))
    };
    Ok(acts
        .iter()
        .filter_map(|a| {
            let d = fit_import::decode(&std::fs::read(storage::fit_path(db.dir(), &a.id)).ok()?).ok()?;
            let (ftp, hr) = th.for_activity(a, tz);
            // the ride's own FTP first, as on its page
            let ftp_w = a.ftp_w.or(ftp);
            Some((a.id.clone(), an::ride_profile(&an::AnalysisInput { samples: &d.samples, ftp_w, hr }, PROFILE_STEPS)?))
        })
        .collect())
}

#[tauri::command]
pub async fn ride_profiles(app: AppHandle, ids: Vec<String>, tz_offset_min: i32) -> Result<HashMap<String, an::RideProfile>, String> {
    blocking(app, move |app| ride_profiles_for(&app.state::<Db>(), &ids, tz_offset_min)).await
}

/// The planned workout lined up with a ride (D-55).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityWorkout {
    pub session_id: String,
    pub title: String,
    pub planned_tss: f64,
    pub planned_duration_s: u32,
    pub segments: Vec<crate::ride::ChartSegment>,
    pub fit: WorkoutFit,
    /// Its efforts as they were ridden (`ride_insight` shows them).
    #[serde(skip)]
    pub efforts: Option<Efforts>,
}

/// `activity_workout`: the session the ride stands for (paired as the Calendar pairs
/// them: never one that refused it), and its workout lined up with the ride when it can be.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedFit {
    pub session_id: Option<String>,
    pub workout: Option<ActivityWorkout>,
}

/// The session of `a`, paired exactly as the Calendar pairs them: the day's sessions plus
/// any the activity points at or that point at it, over all activities.
fn session_of(conn: &rusqlite::Connection, a: &Activity, tz: i32) -> Result<Option<String>, String> {
    let day = Day::of_ms(a.start_time, tz);
    let mut sessions = crate::plan::sessions_between(conn, day, day)?;
    for s in storage::list::<PlannedSession>(conn)? {
        let linked = a.session_id.as_deref() == Some(s.id.as_str()) || s.activity_id.as_deref() == Some(a.id.as_str());
        if !s.deleted && linked && !sessions.iter().any(|x| x.id == s.id) {
            sessions.push(s);
        }
    }
    let all = storage::list::<Activity>(conn)?;
    let library = crate::plan::library_workouts(conn, &sessions);
    let states = crate::plan::paired_states(&sessions, &all, day, day, &library, day, tz);
    Ok(states.into_iter().find(|s| s.activity_id.as_deref() == Some(a.id.as_str())).map(|s| s.id))
}

pub(crate) fn planned_fit(db: &Db, id: &str, tz: i32) -> Result<PlannedFit, String> {
    let (a, sid) = {
        let conn = db.conn();
        let a = storage::get::<Activity>(&conn, id)?.filter(|a| !a.deleted).ok_or("Activity not found")?;
        // Strength (D-63) has no power to line up with.
        if a.sport == Sport::Strength {
            return Ok(PlannedFit { session_id: None, workout: None });
        }
        let sid = session_of(&conn, &a, tz)?;
        (a, sid)
    };
    let Some(session_id) = sid.clone() else { return Ok(PlannedFit { session_id: None, workout: None }) };
    let workout = lined_up(db, &a, session_id)?;
    Ok(PlannedFit { session_id: sid, workout })
}

/// The workout of `session_id` lined up with ride `a`, when it has a FIT file and the
/// session a playable workout.
fn lined_up(db: &Db, a: &Activity, session_id: String) -> Result<Option<ActivityWorkout>, String> {
    let id = a.id.as_str();
    let path = storage::fit_path(db.dir(), id);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the FIT file: {e}"))?;
    let d = fit_import::decode(&bytes).map_err(|e| e.to_string())?;
    let session = crate::plan::get_session(&db.conn(), &session_id)?;
    // a session whose workout can no longer be built (a deleted library workout) has nothing to compare
    let loaded = crate::plan::session_workout(&db.conn(), &session_id);
    let program = loaded.and_then(|(w, workout_id)| crate::ride::indoor_program(db, &w, Some(&session_id), workout_id.as_deref()));
    let w = match program {
        Ok((w, _)) => w,
        Err(e) => {
            log::warn!("activity_workout: session {session_id} has no playable workout: {e}");
            return Ok(None);
        }
    };
    let timeline = w.timeline();
    // laps carry this session's step indices only for a ride started from it, not a same-day ride of another workout
    let trust_step_index = a.source == Source::App && a.session_id.as_deref() == Some(session_id.as_str());
    let power: Vec<Option<f64>> = d.samples.iter().map(|s| s.power_w).collect();
    let Some(fit) =
        fit_workout(timeline.segments(), a.ftp_w, &d.laps, &power, trust_step_index)
    else {
        return Ok(None);
    };
    let hr: Vec<Option<f64>> = d.samples.iter().map(|s| s.hr_bpm.filter(|h| *h > 0).map(f64::from)).collect();
    let efforts = efforts::from_plan(timeline.segments(), &fit, &power, &hr);
    Ok(Some(ActivityWorkout {
        efforts,
        session_id,
        title: session.title,
        planned_tss: session.target_tss,
        planned_duration_s: w.total_duration_s(),
        segments: crate::ride::chart_segments(&timeline),
        fit,
    }))
}

#[tauri::command]
pub async fn activity_workout(app: AppHandle, id: String, tz_offset_min: Option<i32>) -> Result<PlannedFit, String> {
    let tz = crate::wear::tz(tz_offset_min);
    blocking(app, move |app| planned_fit(&app.state::<Db>(), &id, tz)).await
}

// ---------------------------------------------------------------------------
// FIT import

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailure {
    pub file: String,
    pub error: String,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub imported: Vec<Activity>,
    /// File names skipped as duplicates.
    pub duplicates: Vec<String>,
    pub failed: Vec<ImportFailure>,
}

/// Indoor, road, gravel and MTB are one family for duplicate detection (D-38).
fn family(s: Sport) -> Sport {
    if s.is_cycling() { Sport::Cycling } else { s }
}

fn is_cycling(s: Sport) -> bool {
    s.is_cycling()
}

/// Same sport family and start within ±2 min of a known activity.
pub fn is_duplicate(known: &[Activity], sport: Sport, start_ms: i64) -> bool {
    known
        .iter()
        .any(|a| !a.deleted && family(a.sport) == family(sport) && (a.start_time - start_ms).abs() <= DUPLICATE_WINDOW_MS)
}

/// Short English label of a sport, used as the name of unnamed imports.
pub fn sport_label(s: Sport) -> &'static str {
    match s {
        Sport::IndoorCycling => "Indoor ride",
        Sport::Cycling => "Road ride",
        Sport::GravelCycling => "Gravel ride",
        Sport::MountainBiking => "MTB ride",
        Sport::Running => "Run",
        Sport::Walking => "Walk",
        Sport::Swimming => "Swim",
        Sport::Strength => "Strength",
        Sport::Other => "Activity",
    }
}

/// Generic names devices give from their sport profiles ("Bike", "Cycling", "Run"…).
const GENERIC_NAMES: &[&str] = &[
    "bike", "biking", "cycling", "cycle", "ride", "road", "road cycling", "road bike", "indoor", "indoor cycling", "indoor bike",
    "indoor ride", "virtual ride", "virtual cycling", "trainer", "e-bike", "ebike", "gravel", "mtb", "mountain bike", "mountain biking",
    "run", "running", "treadmill", "trail run", "trail running", "walk", "walking", "hike", "hiking", "swim", "swimming",
    "pool swim", "open water", "strength", "strength training", "training", "cardio", "generic", "other", "workout", "activity",
];

/// The decoded name, unless empty or a generic sport-profile name: then the sport label.
pub fn import_name(decoded: Option<&str>, sport: Sport) -> String {
    match decoded.map(str::trim) {
        Some(n) if !n.is_empty() && !GENERIC_NAMES.contains(&n.to_lowercase().as_str()) => n.to_string(),
        _ => sport_label(sport).to_string(),
    }
}

/// Where an imported file comes from and what the caller already knows about it.
#[derive(Clone, PartialEq, Debug)]
pub struct ImportMeta {
    pub source: Source,
    /// The activity on Garmin Connect (pulled activities).
    pub garmin_id: Option<i64>,
    /// A name to use instead of the file's (still replaced by the sport label when generic).
    pub name: Option<String>,
    /// Perceived effort 1–10 (Garmin's, D-23).
    pub rpe: Option<u8>,
}

impl ImportMeta {
    /// A file picked or dropped by the rider.
    pub fn fit_file() -> Self {
        ImportMeta { source: Source::FitImport, garmin_id: None, name: None, rpe: None }
    }
}

/// Build the activity of a decoded file.
fn build(d: &Decoded, id: String, meta: &ImportMeta, ftp_w: Option<f64>, hr: Option<HrProfile>, now_ms: i64) -> Result<Activity, String> {
    let name = meta.name.as_deref().filter(|n| !n.trim().is_empty()).or(d.name.as_deref());
    let mut a = Activity::from_samples(
        NewActivity {
            id,
            now_ms,
            start_time_ms: d.start_time_ms,
            name: import_name(name, d.sport),
            source: meta.source,
            sport: d.sport,
            // a watch ride of a pushed plan session carries its title (matching by name)
            workout_name: d.workout_name.clone(),
            duration_s: d.duration_s,
            // non-cycling activities count through hrTSS only (D-33)
            ftp_w: if is_cycling(d.sport) { ftp_w } else { None },
            planned_tss: None,
            rpe: meta.rpe.filter(|r| velo_core::activity::validate_rpe(*r).is_ok()),
            notes: None,
            bike_id: None,
            hr,
            workout_id: None,
            session_id: None,
        },
        &d.samples,
    )
    .map_err(|e| e.to_string())?;
    a.duration_s = d.duration_s.max(a.moving_s);
    if d.distance_m.is_some() {
        a.distance_m = d.distance_m;
    }
    a.set_file_values(d);
    a.garmin_id = meta.garmin_id;
    warn_if_inflated(&a);
    Ok(a)
}

/// Import one FIT file: decode, duplicate check (same family, ±2 min, against the
/// stored activities), FTP at its date (D-33), the HR profile (hrTSS), the default bike
/// (D-38); then the original bytes as `activities/{id}.fit` and the record.
/// `Ok(None)` = a duplicate, nothing stored.
pub fn import_one(db: &Db, bytes: &[u8], meta: ImportMeta, now_ms: i64) -> Result<Option<Activity>, String> {
    let d = fit_import::decode(bytes).map_err(|e| e.to_string())?;
    let (known, th, bikes) = {
        let conn = db.conn();
        (storage::list::<Activity>(&conn)?, crate::thresholds::snapshot(&conn), storage::list::<velo_core::wear::Bike>(&conn)?)
    };
    if is_duplicate(&known, d.sport, d.start_time_ms) {
        return Ok(None);
    }
    let id = ulid::Ulid::generate().to_string();
    // FTP and HR anchors of its start day (D-50)
    let day = Day::of_ms(d.start_time_ms, crate::wear::tz(None));
    let mut a = build(&d, id.clone(), &meta, th.ftp_at(day), th.hr_profile_at(day), now_ms)?;
    // default bike for its ride type and date (D-38)
    if a.sport.is_cycling() {
        a.bike_id = velo_core::wear::auto_bike(&bikes, a.sport, a.start_time, crate::wear::tz(None));
    }
    let path = storage::fit_path(db.dir(), &id);
    storage::write_atomic(&path, bytes).map_err(|e| format!("cannot store the file: {e}"))?;
    if let Err(e) = storage::put(&db.conn(), &a) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(Some(a))
}

/// Import FIT files: `(display name, bytes or read error)`, in order. Later files are
/// also checked against earlier ones of the same batch.
pub fn import_files(db: &Db, files: Vec<(String, Result<Vec<u8>, String>)>, now_ms: i64) -> Result<ImportReport, String> {
    let mut report = ImportReport::default();
    for (file, bytes) in files {
        match bytes.and_then(|b| import_one(db, &b, ImportMeta::fit_file(), now_ms)) {
            Ok(Some(a)) => report.imported.push(a),
            Ok(None) => report.duplicates.push(file),
            Err(error) => report.failed.push(ImportFailure { file, error }),
        }
    }
    Ok(report)
}

/// Last path segment of a picked file, percent-decoded (`content://…/document/primary%3ADownload%2Fride.fit` → `ride.fit`).
fn display_name(raw: &str) -> String {
    let decoded = percent_decode(raw);
    let tail = decoded.rsplit(['/', '\\']).next().unwrap_or(&decoded);
    let tail = tail.rsplit(':').next().unwrap_or(tail);
    if tail.is_empty() { decoded.clone() } else { tail.to_string() }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pick FIT files and import them (desktop: open dialog filtered on `.fit`; Android: the
/// system picker returns `content://` URIs, read through the fs plugin's content
/// resolver). Cancelling gives an empty report.
#[tauri::command]
pub async fn activity_import_pick(app: AppHandle) -> Result<ImportReport, String> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::FsExt;

    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_title("Import FIT activities");
    // Android maps filters to MIME types and `.fit` has none (or an odd one): no filter.
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("FIT activity", &["fit", "FIT"]);
    dialog.pick_files(move |p| {
        let _ = tx.send(p);
    });
    let Some(paths) = rx.await.map_err(|e| e.to_string())? else { return Ok(ImportReport::default()) };
    blocking(app, move |app| {
        let files = paths
            .into_iter()
            .map(|p| {
                let name = display_name(&p.to_string());
                let bytes = app.fs().read(p).map_err(|e| format!("cannot read the file: {e}"));
                (name, bytes)
            })
            .collect();
        import_files(&app.state::<Db>(), files, storage::now_ms())
    })
    .await
}

// ---------------------------------------------------------------------------
// Goals

/// Goals from the UI (`goals_set`): no `updatedAt`; 0 or less clears a goal.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GoalsInput {
    pub weekly_distance_km: Option<f64>,
    pub weekly_hours: Option<f64>,
    pub weekly_ascent_m: Option<f64>,
    pub weekly_tss: Option<f64>,
    pub monthly: an::Targets,
    pub yearly: an::Targets,
}

impl GoalsInput {
    pub fn sanitized(self, now_ms: i64) -> Goals {
        let pos = |v: Option<f64>, max: f64| v.filter(|x| x.is_finite() && *x > 0.0).map(|x| x.min(max));
        // `weeks` in the period: a week's limits, that many times.
        let clean = |t: an::Targets, weeks: f64| an::Targets {
            distance_km: pos(t.distance_km, 10_000.0 * weeks),
            hours: pos(t.hours, 100.0 * weeks),
            ascent_m: pos(t.ascent_m, 100_000.0 * weeks),
            tss: pos(t.tss, 5_000.0 * weeks),
        };
        let week = clean(
            an::Targets { distance_km: self.weekly_distance_km, hours: self.weekly_hours, ascent_m: self.weekly_ascent_m, tss: self.weekly_tss },
            1.0,
        );
        Goals {
            updated_at: now_ms,
            weekly_distance_km: week.distance_km,
            weekly_hours: week.hours,
            weekly_ascent_m: week.ascent_m,
            weekly_tss: week.tss,
            monthly: clean(self.monthly, 5.0),
            yearly: clean(self.yearly, 53.0),
        }
    }
}

#[tauri::command]
pub async fn goals_set(app: AppHandle, goals: GoalsInput) -> Result<Goals, String> {
    blocking(app, move |app| {
        let db = app.state::<Db>();
        let conn = db.conn();
        let g = goals.sanitized(storage::stamp(&conn, "settings", "goals", storage::now_ms()));
        storage::put(&conn, &g)?;
        Ok(g)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::Rides;
    use crate::testutil::{bike, ftp_entry, new_activity, rider, sample, samples, session, store_with_fit, stored, test_db, TestDb, DAY_MS, NOW as T0};
    use crate::thresholds::{self, EntryInput};
    use velo_core::analytics::workout_fit::AlignMethod;
    use velo_core::plan::SessionKind;
    use velo_core::ride::Sample;
    use velo_core::threshold::{Metric, Threshold, ThresholdSource};

    fn tz() -> i32 {
        crate::wear::tz(None)
    }

    /// The device's local day of a time.
    fn day(ms: i64) -> Day {
        Day::of_ms(ms, tz())
    }

    fn act(id: &str, sport: Sport, source: Source, start: i64, ftp_w: Option<f64>) -> Activity {
        Activity::from_samples(NewActivity { ftp_w, ..new_activity(id, sport, source, start) }, &samples(120)).unwrap()
    }

    fn app_ride(id: &str, start: i64) -> Activity {
        act(id, Sport::IndoorCycling, Source::App, start, Some(200.0))
    }

    /// A FIT file of a 2-minute ride (our own encoder) starting at `start`.
    fn fit(sport: Sport, start: i64, name: &str) -> Vec<u8> {
        let a = Activity { name: name.into(), ..act("x", sport, Source::App, start, Some(200.0)) };
        crate::testutil::fit(&a)
    }

    fn activity_workout_for(db: &Db, id: &str, tz: i32) -> Result<Option<ActivityWorkout>, String> {
        planned_fit(db, id, tz).map(|p| p.workout)
    }

    /// Store `a` with the FIT file of a ride through every step of session `s1`; returns
    /// how many steps it has.
    fn store_ridden_s1(db: &Db, a: &Activity) -> usize {
        let (w, _) = crate::plan::session_workout(&db.conn(), "s1").unwrap();
        let (w, _) = crate::ride::indoor_program(db, &w, Some("s1"), None).unwrap();
        let tl = w.timeline();
        let samples: Vec<Sample> = (0..w.total_duration_s())
            .map(|t| {
                let segment = tl.segments().iter().position(|g| t >= g.start_s && t < g.start_s + g.duration_s);
                Sample { segment, ..sample(t) }
            })
            .collect();
        storage::put(&db.conn(), a).unwrap();
        storage::write_atomic(&storage::fit_path(db.dir(), &a.id), &velo_core::fit::encode_activity(a, &samples, a.start_time)).unwrap();
        tl.segments().len()
    }

    fn s1(kind: SessionKind) -> PlannedSession {
        session("s1", Day::of_ms(T0, 0), kind)
    }

    /// The laps of a ride paired only by its day may be another workout's.
    #[test]
    fn workout_trusts_the_step_index_of_a_linked_ride_only() {
        for linked in [true, false] {
            let db = test_db();
            storage::put(&db.conn(), &s1(SessionKind::FtpTest)).unwrap();
            let mut a = app_ride("a", T0);
            a.session_id = linked.then(|| "s1".into());
            a.workout_name = Some("Session s1".into());
            let steps = store_ridden_s1(&db, &a);
            let r = activity_workout_for(&db, "a", 0).unwrap().expect("a fit");
            assert_eq!(r.session_id, "s1");
            assert_eq!(r.fit.method == AlignMethod::StepIndex, linked);
            if linked {
                assert_eq!(r.segments.len(), steps);
            }
        }
    }

    #[test]
    fn workout_pairs_like_calendar_two_rides_one_day() {
        let db = test_db();
        storage::put(&db.conn(), &s1(SessionKind::FtpTest)).unwrap();
        store_with_fit(&db, &Activity { tss: Some(30.0), workout_name: Some("Session s1".into()), ..app_ride("low", T0) });
        // the higher-load ride has laps lining up with the planned segments (no session link: paired by the day)
        store_ridden_s1(&db, &Activity { tss: Some(80.0), workout_name: Some("Session s1".into()), ..app_ride("high", T0 + 3 * 3_600_000) });
        assert_eq!(activity_workout_for(&db, "low", 0).unwrap(), None);
        let r = activity_workout_for(&db, "high", 0).unwrap().expect("the higher load");
        assert_eq!(r.session_id, "s1");
        assert_eq!(r.planned_tss, 50.0);
    }

    #[test]
    fn no_workout_without_a_file_or_a_session_to_ride() {
        let linked = |id: &str| Activity { session_id: Some("s1".into()), ..app_ride(id, T0) };
        let deleted = PlannedSession { deleted: true, ..s1(SessionKind::FtpTest) };
        let library_workout_gone = s1(SessionKind::Library { workout_id: "gone".into() });
        for s in [deleted, library_workout_gone] {
            let db = test_db();
            storage::put(&db.conn(), &s).unwrap();
            store_with_fit(&db, &linked("a"));
            assert_eq!(activity_workout_for(&db, "a", 0).unwrap(), None, "{s:?}");
        }
        let db = test_db();
        store_with_fit(&db, &app_ride("nosession", T0));
        assert_eq!(activity_workout_for(&db, "nosession", 0).unwrap(), None);
        storage::put(&db.conn(), &s1(SessionKind::FtpTest)).unwrap();
        storage::put(&db.conn(), &linked("nofit")).unwrap();
        assert_eq!(activity_workout_for(&db, "nofit", 0).unwrap(), None);
        assert_eq!(planned_fit(&db, "nofit", 0).unwrap().session_id.as_deref(), Some("s1"), "stands for s1: the note shows");
    }

    #[test]
    fn a_strength_recording_has_no_workout_to_line_up() {
        let db = test_db();
        let kind = SessionKind::Strength { session: velo_core::strength::StrengthSession::Legs, exercises: vec![] };
        storage::put(&db.conn(), &s1(kind)).unwrap();
        store_with_fit(&db, &Activity { session_id: Some("s1".into()), sport: Sport::Strength, ..app_ride("g", T0) });
        assert_eq!(planned_fit(&db, "g", 0).unwrap(), PlannedFit { session_id: None, workout: None });
    }

    #[test]
    fn a_ride_the_session_refused_stands_for_no_session() {
        let db = test_db();
        let a = Activity { session_id: Some("s1".into()), workout_name: Some("Session s1".into()), ..app_ride("a", T0) };
        storage::put(&db.conn(), &PlannedSession { refused: vec!["a".into()], ..s1(SessionKind::FtpTest) }).unwrap();
        store_ridden_s1(&db, &a);
        assert_eq!(planned_fit(&db, "a", 0).unwrap(), PlannedFit { session_id: None, workout: None });
        // counted again: lined up
        crate::plan::count_ride(&db.conn(), "s1", "a", T0 + 1).unwrap();
        let p = planned_fit(&db, "a", 0).unwrap();
        assert_eq!((p.session_id.as_deref(), p.workout.map(|w| w.session_id)), (Some("s1"), Some("s1".into())));
    }

    #[test]
    fn duplicates_by_family_and_window() {
        let known = [act("a", Sport::IndoorCycling, Source::App, T0, Some(250.0))];
        assert!(is_duplicate(&known, Sport::Cycling, T0 + 120_000), "indoor/outdoor are one family");
        assert!(is_duplicate(&known, Sport::IndoorCycling, T0 - 90_000));
        assert!(!is_duplicate(&known, Sport::Cycling, T0 + 121_000));
        assert!(!is_duplicate(&known, Sport::Running, T0));
        let mut gone = known[0].clone();
        gone.delete(2);
        assert!(!is_duplicate(&[gone], Sport::Cycling, T0), "tombstones do not count");
    }

    #[test]
    fn names_of_imports() {
        assert_eq!(import_name(Some("Sweet spot 3x10"), Sport::IndoorCycling), "Sweet spot 3x10");
        assert_eq!(import_name(Some(" Bike "), Sport::Cycling), "Road ride");
        assert_eq!(import_name(Some("CYCLING"), Sport::IndoorCycling), "Indoor ride");
        assert_eq!(import_name(Some("Run"), Sport::Running), "Run");
        assert_eq!(import_name(Some(""), Sport::Walking), "Walk");
        assert_eq!(import_name(None, Sport::Other), "Activity");
    }

    #[test]
    fn display_names() {
        assert_eq!(display_name("/home/me/rides/a b.fit"), "a b.fit");
        assert_eq!(display_name("content://com.android.externalstorage.documents/document/primary%3ADownload%2Fride.fit"), "ride.fit");
        assert_eq!(display_name("C:\\rides\\x.FIT"), "x.FIT");
        assert_eq!(display_name("bad%zz%4"), "bad%zz%4");
    }

    #[test]
    fn import_dedupes_sets_ftp_and_keeps_the_file() {
        let db = test_db();
        storage::save_rider_settings(&db.conn(), 280.0, 70.0, 1).unwrap();
        let app_ride = act("app", Sport::IndoorCycling, Source::App, T0 - DAY_MS, Some(250.0));
        storage::put(&db.conn(), &app_ride).unwrap();
        // history: 250 from the app ride's day, 280 (the current FTP) from "today" = the day after T0
        thresholds::migrate(&db, T0 + DAY_MS, tz());

        let files = vec![
            ("a.fit".to_string(), Ok(fit(Sport::Cycling, T0, "Bike"))),
            // same ride again in the batch (outdoor vs indoor counts as one family)
            ("a-copy.fit".to_string(), Ok(fit(Sport::IndoorCycling, T0 + 60_000, "Bike"))),
            // the stored app ride
            ("app.fit".to_string(), Ok(fit(Sport::IndoorCycling, T0 - DAY_MS + 30_000, "SST"))),
            ("run.fit".to_string(), Ok(fit(Sport::Running, T0 + 60_000, "Morning jog"))),
            ("junk.fit".to_string(), Ok(b"not a fit".to_vec())),
            ("missing.fit".to_string(), Err("cannot read the file".to_string())),
            ("early.fit".to_string(), Ok(fit(Sport::IndoorCycling, T0 - 30 * DAY_MS, "Old ride"))),
        ];
        let r = import_files(&db, files, 99).unwrap();
        assert_eq!(r.duplicates, ["a-copy.fit", "app.fit"]);
        assert_eq!(r.failed.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["junk.fit", "missing.fit"]);
        assert_eq!(r.failed[1].error, "cannot read the file");
        let names: Vec<_> = r.imported.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Road ride", "Morning jog", "Old ride"]);

        let ride = &r.imported[0];
        assert_eq!((ride.source, ride.sport, ride.start_time), (Source::FitImport, Sport::Cycling, T0));
        assert_eq!(ride.ftp_w, Some(250.0), "FTP in the history on its day");
        assert!(ride.tss.is_some() && ride.analysis.is_some());
        assert_eq!(ride.id.len(), 26);
        assert_eq!(std::fs::read(storage::fit_path(db.dir(), &ride.id)).unwrap(), fit(Sport::Cycling, T0, "Bike"));
        assert_eq!(storage::get::<Activity>(&db.conn(), &ride.id).unwrap().as_ref(), Some(ride));

        let run = &r.imported[1];
        assert_eq!((run.sport, run.ftp_w, run.tss), (Sport::Running, None, None), "non-cycling: hrTSS only");
        assert_eq!(r.imported[2].ftp_w, Some(250.0), "before the first entry: the first value extends backwards");
        assert_eq!(storage::list::<Activity>(&db.conn()).unwrap().len(), 4);

        // importing again: all duplicates
        let again = import_files(&db, vec![("a.fit".into(), Ok(fit(Sport::Cycling, T0, "Bike")))], 100).unwrap();
        assert_eq!((again.imported.len(), again.duplicates.len()), (0, 1));
    }

    #[test]
    fn import_one_with_garmin_meta() {
        let db = test_db();
        let meta = |name: &str, rpe: Option<u8>| ImportMeta { source: Source::Garmin, garmin_id: Some(42), name: Some(name.into()), rpe };
        let a = import_one(&db, &fit(Sport::IndoorCycling, T0, "Bike"), meta("Zwift: Watopia", Some(6)), 9).unwrap().unwrap();
        assert_eq!((a.source, a.garmin_id, a.name.as_str(), a.rpe), (Source::Garmin, Some(42), "Zwift: Watopia", Some(6)));
        assert_eq!(stored(&db, &a.id).garmin_id, Some(42));
        assert!(storage::fit_path(db.dir(), &a.id).exists());
        assert_eq!(import_one(&db, &fit(Sport::Cycling, T0 + 60_000, "Bike"), meta("x", None), 9).unwrap(), None, "duplicate");
        // a generic Garmin name falls back to the sport label; a blank one to the file's; a bad RPE is dropped
        let b = import_one(&db, &fit(Sport::Cycling, T0 + DAY_MS, "Bike"), meta("Cycling", Some(11)), 9).unwrap().unwrap();
        assert_eq!((b.name.as_str(), b.rpe), ("Road ride", None));
        let c = import_one(&db, &fit(Sport::Running, T0 + 2 * DAY_MS, "Lunch run"), meta(" ", None), 9).unwrap().unwrap();
        assert_eq!(c.name, "Lunch run");
        assert!(import_one(&db, b"junk", meta("x", None), 9).is_err());
    }

    #[test]
    fn an_import_keeps_the_files_workout_name_apart_from_garmins_name() {
        let db = test_db();
        let meta = ImportMeta { source: Source::Garmin, garmin_id: Some(7), name: Some("Morning ride".into()), rpe: None };
        let a = import_one(&db, &fit(Sport::Cycling, T0, "VO2 5x3"), meta, 9).unwrap().unwrap();
        assert_eq!((a.name.as_str(), a.workout_name.as_deref()), ("Morning ride", Some("VO2 5x3")));
        assert_eq!(stored(&db, &a.id).workout_name.as_deref(), Some("VO2 5x3"));
    }

    #[test]
    fn import_keeps_gravel_and_assigns_the_default_bike() {
        use velo_core::wear::{Bike, DefaultFrom, RideType};
        let db = test_db();
        let from = Day::parse("2026-01-01").unwrap();
        let bike = Bike { defaults: vec![DefaultFrom { ride_type: RideType::Gravel, from }], ..bike("g") };
        storage::put(&db.conn(), &bike).unwrap();
        let files = vec![
            ("g.fit".to_string(), Ok(fit(Sport::GravelCycling, T0, "Bike"))),
            ("m.fit".to_string(), Ok(fit(Sport::MountainBiking, T0 + DAY_MS, "Bike"))),
        ];
        let r = import_files(&db, files, 99).unwrap();
        let got: Vec<_> = r.imported.iter().map(|a| (a.sport, a.name.as_str(), a.bike_id.as_deref())).collect();
        assert_eq!(
            got,
            [(Sport::GravelCycling, "Gravel ride", Some("g")), (Sport::MountainBiking, "MTB ride", None)]
        );
    }

    /// `fit`, followed by a chained file whose session climbed `ascent` m.
    fn hilly_fit(start: i64, ascent: u16) -> Vec<u8> {
        let mut data = vec![
            0x40, 0, 0, 18, 0, 1, 22, 2, 0x84, // definition: session, total_ascent (u16)
            0x00,
        ];
        data.extend(ascent.to_le_bytes());
        let mut file = vec![12u8, 0x20];
        file.extend(2132u16.to_le_bytes());
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(b".FIT");
        file.extend(data);
        file.extend(velo_core::fit::crc16(&file).to_le_bytes());
        let mut out = fit(Sport::Cycling, start, "Hills");
        out.extend(file);
        out
    }

    /// Run with `cargo test -p velo-app --release dashboard_with_3000 -- --ignored --nocapture`
    /// (and without `--release`). Ignored: a busy machine would fail it.
    #[test]
    #[ignore]
    fn dashboard_with_3000_activities_is_fast() {
        let db = test_db();
        storage::save_rider_settings(&db.conn(), 200.0, 70.0, 1).unwrap();
        for i in 0..3000i64 {
            let mut a = act(&format!("a{i:04}"), Sport::Cycling, Source::Garmin, T0 - i * 8 * 365 * DAY_MS / 3000, Some(200.0));
            a.tss = Some(60.0 + (i % 50) as f64);
            a.distance_m = Some(40_000.0);
            // a full set of bests, as a ride over 3 h has
            a.analysis.as_mut().unwrap().power_bests = an::BEST_DURATIONS_S
                .iter()
                .map(|&duration_s| an::Best { duration_s, watts: 200.0 + 2000.0 / f64::from(duration_s) + (i % 7) as f64 })
                .collect();
            storage::put(&db.conn(), &a).unwrap();
        }
        let t = std::time::Instant::now();
        let d = dashboard_for(&db, T0, 60, 100_000).unwrap();
        let took = t.elapsed();
        println!("dashboard over {} days: {took:?}", d.base.fitness.len());
        let t = std::time::Instant::now();
        let json = serde_json::to_vec(&d).unwrap().len();
        println!("as JSON: {} kB in {:?}", json / 1024, t.elapsed());
        assert!(took.as_millis() < 1000, "{took:?}");
    }

    #[test]
    fn ascent_is_stored_on_import_and_by_the_backfill() {
        let db = test_db();
        let a = import_one(&db, &hilly_fit(T0, 420), ImportMeta::fit_file(), 9).unwrap().unwrap();
        assert_eq!(a.analysis.as_ref().unwrap().ascent_m, Some(420.0));
        // an activity analysed before v4
        let mut old = a.clone();
        let an = old.analysis.as_mut().unwrap();
        (an.version, an.ascent_m) = (3, None);
        storage::put(&db.conn(), &old).unwrap();
        assert_eq!(backfill(&db, T0), 1);
        let got = stored(&db, &a.id);
        assert_eq!(got.analysis.unwrap().ascent_m, Some(420.0));
    }

    #[test]
    fn backfill_fills_missing_analysis_and_keeps_updated_at() {
        let db = test_db();
        storage::save_rider_settings(&db.conn(), 200.0, 70.0, 1).unwrap();
        let mut old = app_ride("old", T0);
        old.analysis = None;
        old.updated_at = 5;
        let mut outdated = app_ride("outdated", T0 + DAY_MS);
        outdated.analysis.as_mut().unwrap().version = 0;
        // Saved by an app before version 6, which drops the fields it doesn't know.
        let mut stripped = app_ride("stripped", T0 + 5 * DAY_MS);
        stripped.analysis.as_mut().unwrap().fields = 0;
        let mut no_file = app_ride("nofile", T0 + 2 * DAY_MS);
        no_file.analysis = None;
        let mut bad_file = app_ride("bad", T0 + 3 * DAY_MS);
        bad_file.analysis = None;
        let current = app_ride("current", T0 + 4 * DAY_MS);
        for a in [&old, &outdated, &stripped, &no_file, &bad_file, &current] {
            storage::put(&db.conn(), a).unwrap();
        }
        for id in ["old", "outdated", "stripped", "current"] {
            storage::write_atomic(&storage::fit_path(db.dir(), id), &fit(Sport::IndoorCycling, T0, "R")).unwrap();
        }
        storage::write_atomic(&storage::fit_path(db.dir(), "bad"), b"garbage").unwrap();

        assert_eq!(backfill(&db, T0), 3);
        assert_eq!(stored(&db, "stripped").analysis.unwrap().fields, ANALYSIS_VERSION);
        let got = stored(&db, "old");
        let an = got.analysis.unwrap();
        assert_eq!(an.version, ANALYSIS_VERSION);
        assert!(an.zone_s.is_some() && !an.power_bests.is_empty(), "analysed with the rider FTP");
        assert_eq!(got.updated_at, 5, "derived data keeps updatedAt");
        assert_eq!(stored(&db, "outdated").analysis.unwrap().version, ANALYSIS_VERSION);
        assert!(stored(&db, "nofile").analysis.is_none());
        assert!(stored(&db, "bad").analysis.is_none());
        assert_eq!(backfill(&db, T0), 0, "nothing left");
    }

    /// A rider of 75 kg with that FTP and, with a max HR, a resting HR of 46.
    fn rider_db(ftp_w: f64, max_hr: Option<u16>) -> TestDb {
        let db = test_db();
        let r = storage::RiderSettings { weight_kg: 75.0, max_hr, resting_hr: max_hr.map(|_| 46), ..rider(ftp_w) };
        storage::put(&db.conn(), &r).unwrap();
        db
    }

    /// A manual FTP from that day on.
    fn ftp_from(from: Day, value: f64) -> EntryInput {
        EntryInput::new(Metric::Ftp, value, from, ThresholdSource::Manual)
    }

    fn input(ftp_w: f64, max_hr: Option<u16>) -> settings::RiderInput {
        settings::RiderInput { ftp_w, weight_kg: 75.0, max_hr, resting_hr: max_hr.map(|_| 46), birth_year: None, lthr_bpm: None }
    }

    #[test]
    fn migration_seeds_from_app_snapshots_and_ignores_imports() {
        let db = rider_db(290.0, Some(213));
        for a in [
            act("imp", Sport::Cycling, Source::Garmin, T0 - 20 * DAY_MS, Some(50.0)),
            act("a1", Sport::IndoorCycling, Source::App, T0 - 10 * DAY_MS, Some(250.0)),
            act("a2", Sport::IndoorCycling, Source::App, T0 - 5 * DAY_MS, Some(250.0)),
            act("a3", Sport::IndoorCycling, Source::App, T0 - DAY_MS, Some(270.0)),
        ] {
            storage::put(&db.conn(), &a).unwrap();
        }
        let now = T0 + 5 * DAY_MS;
        assert_eq!(thresholds::migrate(&db, now, tz()), 4, "250, 270, current 290, max HR");
        let list = storage::list::<Threshold>(&db.conn()).unwrap();
        let mut ftps: Vec<_> = list.iter().filter(|e| e.metric == Metric::Ftp).map(|e| (e.from, e.value)).collect();
        ftps.sort_by_key(|e| e.0);
        assert_eq!(ftps, [(day(T0 - 10 * DAY_MS), 250.0), (day(T0 - DAY_MS), 270.0), (day(now), 290.0)]);
        let hr = list.iter().find(|e| e.metric == Metric::MaxHr).unwrap();
        assert_eq!((hr.value, hr.from), (213.0, day(T0 - 20 * DAY_MS)), "from the earliest activity");
        assert_eq!(thresholds::migrate(&db, now, tz()), 0, "idempotent");
    }

    #[test]
    fn migration_without_app_rides_gives_one_entry_at_the_earliest_day() {
        let db = rider_db(290.0, None);
        storage::put(&db.conn(), &act("imp", Sport::Cycling, Source::Garmin, T0, Some(50.0))).unwrap();
        assert_eq!(thresholds::migrate(&db, T0 + DAY_MS, tz()), 1);
        let e = &storage::list::<Threshold>(&db.conn()).unwrap()[0];
        assert_eq!((e.value, e.from), (290.0, day(T0)));
    }

    #[test]
    fn history_drives_analysis_and_only_impacted_rides_are_rewritten() {
        let (db, rides) = (rider_db(250.0, None), Rides::default());
        let old = act("old", Sport::Cycling, Source::Garmin, T0 - 10 * DAY_MS, Some(50.0));
        let mid = act("mid", Sport::IndoorCycling, Source::App, T0 - 2 * DAY_MS, Some(250.0));
        let new = act("new", Sport::Cycling, Source::Garmin, T0, Some(50.0));
        for a in [&old, &mid, &new] {
            store_with_fit(&db, a);
        }
        thresholds::migrate(&db, T0, tz());
        // bogus 50 W snapshots are repaired from the history; the rider is never frozen into an import
        assert_eq!(reanalyze(&db, T0, Scope::Ids(["old", "mid", "new"].map(String::from).into()), false, tz()), 3);
        let get = |id: &str| stored(&db, id);
        assert_eq!((get("old").ftp_w, get("new").ftp_w), (Some(250.0), Some(250.0)));
        assert!((get("old").intensity_factor.unwrap() - 200.0 / 250.0).abs() < 0.01);

        // a new FTP from the day of "new": only "new" is impacted and rewritten with a fresh updatedAt
        let (old_t, mid_t) = (get("old").updated_at, get("mid").updated_at);
        let (_, ids) = thresholds::save_entry(&db, &rides, ftp_from(day(T0), 290.0), T0 + 5, tz()).unwrap();
        assert_eq!(ids, ["new".to_string()].into());
        assert_eq!(reanalyze(&db, T0 + 10, Scope::Ids(ids), true, tz()), 1);
        assert_eq!((get("new").ftp_w, get("old").ftp_w, get("mid").ftp_w), (Some(290.0), Some(250.0), Some(250.0)));
        assert!(get("new").updated_at > T0 && get("old").updated_at == old_t && get("mid").updated_at == mid_t);
        assert_eq!(storage::rider_settings(&db.conn()).unwrap().unwrap().ftp_w, 290.0, "the value from today is the rider's");
    }

    #[test]
    fn rider_fields_follow_today_and_back_dated_entries_do_not_move_them() {
        let (db, rides) = (rider_db(250.0, None), Rides::default());
        let now = T0 + 30 * DAY_MS;
        let rider_ftp = || storage::rider_settings(&db.conn()).unwrap().unwrap().ftp_w;
        let entries = || storage::list::<Threshold>(&db.conn()).unwrap();
        storage::put(&db.conn(), &act("first", Sport::Cycling, Source::Garmin, T0 - 40 * DAY_MS, None)).unwrap();
        thresholds::migrate(&db, now, tz()); // 250 from T0 - 40 d
        // 270 from T0 + 20 d: it is today's value
        thresholds::save_entry(&db, &rides, ftp_from(day(T0 + 20 * DAY_MS), 270.0), now, tz()).unwrap();
        assert_eq!((rider_ftp(), rides.ftp_w()), (270.0, 270.0));
        // a correction back-dated before it: the history changes, today's value does not
        thresholds::save_entry(&db, &rides, ftp_from(day(T0), 240.0), now, tz()).unwrap();
        assert_eq!(rider_ftp(), 270.0);
        // a value from today: the rider follows (an FTP test entry)
        let (rider, _) = thresholds::apply_rider(&db.conn(), &rides, input(290.0, Some(200)), day(now), ThresholdSource::FtpTest, now + 1, tz()).unwrap();
        assert_eq!((rider.ftp_w, rider.max_hr), (290.0, Some(200)));
        assert_eq!(rides.ftp_w(), 290.0);
        assert!(entries().iter().any(|e| e.value == 290.0 && e.source == ThresholdSource::FtpTest && e.from == day(now)));
        // deleting it gives the previous value back
        let id = entries().iter().find(|e| e.value == 290.0).unwrap().id.clone();
        thresholds::delete_entry(&db, &rides, &id, now + 2, tz()).unwrap();
        assert_eq!(rider_ftp(), 270.0);
        // saving an unchanged value adds nothing
        let n = entries().len();
        thresholds::apply_rider(&db.conn(), &rides, input(270.0, Some(200)), day(now), ThresholdSource::Manual, now + 3, tz()).unwrap();
        assert_eq!(entries().len(), n);
    }

    #[test]
    fn a_back_dated_save_writes_entries_only_for_the_metrics_that_changed() {
        let (db, rides) = (rider_db(250.0, Some(190)), Rides::default());
        let now = T0 + 30 * DAY_MS;
        storage::put(&db.conn(), &act("first", Sport::Cycling, Source::Garmin, T0 - 40 * DAY_MS, None)).unwrap();
        thresholds::migrate(&db, now, tz());
        // max HR 213 from today (a Garmin-like update), FTP untouched
        thresholds::apply_rider(&db.conn(), &rides, input(250.0, Some(213)), day(now), ThresholdSource::Manual, now + 1, tz()).unwrap();
        let count = |m: Metric| storage::list::<Threshold>(&db.conn()).unwrap().iter().filter(|e| e.metric == m).count();
        assert_eq!((count(Metric::Ftp), count(Metric::MaxHr)), (1, 2));
        // an FTP correction back-dated before the max HR change: only the FTP gets an entry
        thresholds::apply_rider(&db.conn(), &rides, input(270.0, Some(213)), day(T0), ThresholdSource::Manual, now + 2, tz()).unwrap();
        assert_eq!((count(Metric::Ftp), count(Metric::MaxHr)), (2, 2), "no spurious max HR entry at the old date");
        assert_eq!(storage::rider_settings(&db.conn()).unwrap().unwrap().max_hr, Some(213));
    }

    #[test]
    fn a_rejected_rider_save_writes_nothing() {
        let (db, rides) = (rider_db(250.0, Some(190)), Rides::default());
        let now = T0 + DAY_MS;
        thresholds::migrate(&db, now, tz());
        let snap = || {
            let conn = db.conn();
            (storage::rider_settings(&conn).unwrap(), storage::list::<Threshold>(&conn).unwrap())
        };
        let before = snap();
        // a valid FTP change next to a max HR outside the history's range: refused as a whole
        let bad = settings::RiderInput { max_hr: Some(99), ..input(290.0, Some(190)) };
        assert!(thresholds::apply_rider(&db.conn(), &rides, bad, day(now), ThresholdSource::Manual, now + 1, tz()).is_err());
        // a date after today is refused too
        let future = day(now).shift(1);
        assert!(thresholds::apply_rider(&db.conn(), &rides, input(290.0, Some(190)), future, ThresholdSource::Manual, now + 2, tz()).is_err());
        assert!(thresholds::save_entry(&db, &rides, ftp_from(future, 290.0), now + 3, tz()).is_err());
        assert_eq!(snap(), before);
    }

    #[test]
    fn a_garmin_value_never_replaces_a_manual_entry_of_its_day() {
        let (db, rides) = (rider_db(250.0, None), Rides::default());
        let now = T0 + DAY_MS;
        let today = day(now);
        thresholds::migrate(&db, now, tz());
        thresholds::save_entry(&db, &rides, ftp_from(today, 270.0), now, tz()).unwrap();
        assert!(thresholds::save_entry(&db, &rides, EntryInput::new(Metric::Ftp, 290.0, today, ThresholdSource::Garmin), now + 1, tz()).is_err());
        assert_eq!(storage::rider_settings(&db.conn()).unwrap().unwrap().ftp_w, 270.0);
    }

    #[test]
    fn reanalysis_keeps_edits_made_meanwhile() {
        let db = test_db();
        let mut a = act("a", Sport::Cycling, Source::Garmin, T0, Some(50.0));
        a.updated_at = 10;
        storage::put(&db.conn(), &a).unwrap();
        // the background job cloned `a` and computed this
        let mut fresh = a.clone();
        fresh.ftp_w = Some(250.0);
        fresh.tss = Some(12.5);
        fresh.intensity_factor = Some(0.8);
        // meanwhile a synced edit renamed it, set an RPE and bumped updatedAt
        let mut edited = a.clone();
        edited.name = "Renamed".into();
        edited.set_rpe(Some(6), 500).unwrap();
        storage::put(&db.conn(), &edited).unwrap();
        assert!(write_analysis(&db, &fresh, 100, true).unwrap());
        let got = stored(&db, "a");
        assert_eq!((got.name.as_str(), got.rpe), ("Renamed", Some(6)), "the edit survives");
        assert_eq!((got.ftp_w, got.tss), (Some(250.0), Some(12.5)), "the analysis lands");
        assert!(got.updated_at > 500, "stamped after the edit it merged with, not after the stale clone");
        // without `touch` the stored updatedAt is kept
        let before = got.updated_at;
        assert!(write_analysis(&db, &fresh, 100, false).unwrap());
        assert_eq!(stored(&db, "a").updated_at, before);
        // a record deleted meanwhile is not resurrected
        let mut gone = got.clone();
        gone.delete(before + 5);
        storage::put(&db.conn(), &gone).unwrap();
        assert!(!write_analysis(&db, &fresh, 100, true).unwrap());
        assert!(stored(&db, "a").deleted);
    }

    #[test]
    fn seeded_histories_of_two_devices_merge_by_id() {
        let seed = || {
            let db = rider_db(290.0, Some(213));
            storage::put(&db.conn(), &act("a", Sport::IndoorCycling, Source::App, T0 - 5 * DAY_MS, Some(250.0))).unwrap();
            thresholds::migrate(&db, T0, tz());
            db
        };
        let (d1, d2) = (seed(), seed());
        let ids = |db: &Db| {
            let mut v: Vec<_> = storage::list::<Threshold>(&db.conn()).unwrap().into_iter().map(|e| e.id).collect();
            v.sort();
            v
        };
        assert_eq!(ids(&d1), ids(&d2), "same ids on both devices: a sync merges them");
        assert!(ids(&d1).iter().all(|i| i.starts_with("seed-")) && ids(&d1).len() == 3);
    }

    #[test]
    fn midnight_buckets_with_the_devices_utc_offset() {
        // 23:30 UTC on 2026-11-21 is already the 22nd at UTC+2
        let late = Day::parse("2026-11-21").unwrap().start_ms(0) + 23 * 3_600_000 + 30 * 60_000;
        let run = |tz: i32| {
            let (db, rides) = (rider_db(250.0, None), Rides::default());
            storage::put(&db.conn(), &act("late", Sport::Cycling, Source::Garmin, late, Some(50.0))).unwrap();
            let now = late + 3 * DAY_MS;
            thresholds::migrate(&db, now, tz);
            let from = Day::parse("2026-11-22").unwrap();
            let (_, ids) = thresholds::save_entry(&db, &rides, ftp_from(from, 290.0), now, tz).unwrap();
            ids
        };
        assert_eq!(run(120), ["late".to_string()].into(), "the ride is on the 22nd for this device");
        assert!(run(0).is_empty(), "in UTC it is the 21st, before the change");
    }

    #[test]
    fn activities_without_a_fit_file_get_their_load_rederived() {
        let (db, rides) = (rider_db(250.0, None), Rides::default());
        // a synced record with the bogus 50 W snapshot and no FIT file
        let mut a = act("nofit", Sport::Cycling, Source::Garmin, T0, Some(50.0));
        a.moving_s = 1800;
        a.np_w = Some(200.0);
        a.avg_power_w = Some(200.0);
        storage::put(&db.conn(), &a).unwrap();
        thresholds::migrate(&db, T0 + DAY_MS, tz());
        let (_, ids) = thresholds::save_entry(&db, &rides, ftp_from(day(T0), 300.0), T0 + DAY_MS, tz()).unwrap();
        assert!(ids.contains("nofit"));
        assert_eq!(reanalyze(&db, T0 + DAY_MS, Scope::Ids(ids), true, tz()), 1);
        let got = stored(&db, "nofit");
        assert_eq!(got.ftp_w, Some(300.0));
        assert!((got.intensity_factor.unwrap() - 200.0 / 300.0).abs() < 1e-9);
        assert!((got.tss.unwrap() - 1800.0 * 200.0 * (200.0 / 300.0) / (300.0 * 3600.0) * 100.0).abs() < 1e-6);
        // the startup backfill (stale analysis only) leaves a file-less record alone
        assert_eq!(reanalyze(&db, T0, Scope::Stale, false, tz()), 0);
    }

    #[test]
    fn the_list_marks_the_entry_the_analysis_reads() {
        let db = test_db();
        let today = day(T0);
        for (id, value, from, updated_at) in [("old", 240.0, -10, 1), ("tie-a", 250.0, -2, 2), ("tie-b", 260.0, -2, 3), ("future", 300.0, 5, 4)] {
            let t = Threshold { updated_at, ..ftp_entry(id, value, today.shift(from)) };
            storage::put(&db.conn(), &t).unwrap();
        }
        let cur: Vec<String> = thresholds::list_view(&db.conn(), today).unwrap().into_iter().filter(|v| v.current).map(|v| v.entry.id).collect();
        assert_eq!(cur, ["tie-b"], "same day: the latest write; a future entry is not current");
        let v = serde_json::to_value(thresholds::list_view(&db.conn(), today).unwrap()).unwrap();
        assert!(v[0].get("current").is_some() && v[0].get("metric").is_some(), "flattened");
    }

    #[test]
    fn hr_profile_change_fills_hr_tss_of_a_power_less_activity() {
        let (db, rides) = (rider_db(250.0, None), Rides::default());
        let run = act("run", Sport::Running, Source::Garmin, T0, None);
        store_with_fit(&db, &run);
        thresholds::migrate(&db, T0, tz());
        assert_eq!(reanalyze(&db, T0, Scope::Ids(["run".to_string()].into()), false, tz()), 1);
        assert_eq!(stored(&db, "run").load(), None, "no HR profile yet");
        let (_, ids) = thresholds::apply_rider(&db.conn(), &rides, input(250.0, Some(213)), day(T0), ThresholdSource::Manual, T0 + 1, tz()).unwrap();
        assert_eq!(ids, ["run".to_string()].into());
        reanalyze(&db, T0 + 2, Scope::Ids(ids), true, tz());
        assert!(stored(&db, "run").analysis.unwrap().hr_tss.is_some());
    }

    #[test]
    fn hr_zone_change_rebins_only_activities_with_hr_and_survives_a_rider_save() {
        use velo_core::hr_zones::{HrZoneMethod, HrZones};
        let (db, rides) = (rider_db(250.0, Some(190)), Rides::default());
        let run = act("run", Sport::Running, Source::Garmin, T0, None);
        let ride = act("ride", Sport::Cycling, Source::Garmin, T0 + DAY_MS, Some(250.0));
        for a in [&run, &ride] {
            store_with_fit(&db, a);
        }
        thresholds::migrate(&db, T0, tz());
        assert_eq!(reanalyze(&db, T0, Scope::Ids(["run", "ride"].map(String::from).into()), false, tz()), 2);
        let get = |id: &str| stored(&db, id);
        let before = get("run").analysis.unwrap().hr_zone_s.unwrap();
        assert_eq!(before.iter().sum::<u32>(), 120, "every second has HR");

        // an invalid model is refused; a valid one re-bins the activities with HR
        let bad = HrZones { limits: [0.7, 0.6, 0.8, 0.9], ..HrZones::default() };
        assert!(thresholds::set_hr_zones(&db.conn(), Some(bad), T0 + 1, tz()).is_err());
        let zones = HrZones::defaults(HrZoneMethod::Lthr);
        let (s, ids) = thresholds::set_hr_zones(&db.conn(), Some(zones), T0 + 1, tz()).unwrap();
        assert_eq!(s.hr_zones, Some(zones));
        assert_eq!(ids, ["run".to_string(), "ride".to_string()].into_iter().collect());
        // resetting to the defaults stores `None`
        assert_eq!(thresholds::set_hr_zones(&db.conn(), Some(HrZones::default()), T0 + 2, tz()).unwrap().0.hr_zones, None);
        thresholds::set_hr_zones(&db.conn(), Some(zones), T0 + 3, tz()).unwrap();
        // saving the rider keeps the zone model
        thresholds::apply_rider(&db.conn(), &rides, input(250.0, Some(190)), day(T0), ThresholdSource::Manual, T0 + 4, tz()).unwrap();
        assert_eq!(storage::rider_settings(&db.conn()).unwrap().unwrap().hr_zones, Some(zones));
    }

    #[test]
    fn analysis_series_and_dashboard() {
        let db = test_db();
        let a = app_ride("a", T0);
        storage::put(&db.conn(), &a).unwrap();
        // no FIT file: the stored analysis, empty series
        let r = activity_analysis_for(&db, "a").unwrap();
        assert_eq!(r.analysis, a.analysis);
        assert!(r.power.is_empty());
        storage::write_atomic(&storage::fit_path(db.dir(), "a"), &fit(Sport::IndoorCycling, T0, "R")).unwrap();
        let r = activity_analysis_for(&db, "a").unwrap();
        assert_eq!((r.power.len(), r.hr.len(), r.cadence.len()), (120, 120, 120));
        assert_eq!(r.power[0], Some(200.0));
        assert!(activity_analysis_for(&db, "zz").is_err());

        storage::put(&db.conn(), &app_ride("no-file", T0)).unwrap();
        let p = ride_profiles_for(&db, &["a".into(), "no-file".into(), "zz".into()], 60).unwrap();
        assert_eq!(p.keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(p["a"].steps.len(), PROFILE_STEPS);

        let d = dashboard_for(&db, T0, 60, 42).unwrap();
        assert_eq!(d.base.today, Day::of_ms(T0, 60));
        assert_eq!(d.base.fitness.len(), 42);
        assert!(d.base.goals.is_empty(), "no goals, no training profile");
        assert!(d.projection.is_empty() && d.planned_weeks.is_empty(), "no plan");
        let v = serde_json::to_value(&d).unwrap();
        assert!(v.get("today").is_some() && v.get("projection").is_some() && v.get("plannedWeeks").is_some(), "flattened");
    }

    #[test]
    fn goals_default_to_training_hours() {
        let db = test_db();
        let t = settings::TrainingSettings { updated_at: 1, ..Default::default() };
        storage::put(&db.conn(), &t).unwrap();
        let g = effective_goals(&db.conn()).unwrap();
        assert_eq!(g.weekly_hours, Some(t.profile.weekly_hours));
        let stored = GoalsInput { weekly_distance_km: Some(100.0), weekly_hours: Some(-1.0), weekly_tss: Some(f64::NAN),
            yearly: an::Targets { distance_km: Some(8000.0), hours: Some(0.0), ascent_m: Some(1e12), tss: None }, ..Default::default() }.sanitized(3);
        assert_eq!((stored.weekly_distance_km, stored.weekly_hours, stored.weekly_tss), (Some(100.0), None, None));
        assert_eq!(stored.yearly, an::Targets { distance_km: Some(8000.0), hours: None, ascent_m: Some(5_300_000.0), tss: None });
        assert_eq!(stored.monthly, an::Targets::default());
        storage::put(&db.conn(), &stored).unwrap();
        assert_eq!(effective_goals(&db.conn()).unwrap(), stored);
    }
}
