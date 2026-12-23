//! The ride recorder: journals the 1 Hz samples to SQLite while a ride runs (crash
//! recovery) and turns the finished ride into a stored [`Activity`] + FIT file.
//!
//! - Samples are flushed every [`FLUSH_EVERY`], and right away when the ride pauses.
//! - On `Finished`: rides under [`MIN_SAVE_S`] of riding are discarded; otherwise the
//!   activity is stored, `activities/{id}.fit` written and the journal cleared.
//!   Either way `ride:recorded` ([`Recorded`]) is emitted, before `ride:finished`.
//! - A ride that never started (ended from `ready`) writes nothing.
//! - A journal left behind by a crash is offered on the Home screen
//!   (`recovery_*` commands in `activities.rs`).
//!
//! The recorder runs inside the ride lock, so its writes are ordered (a flush can never
//! land after the finish that cleared the journal).

use crate::storage::{self, Db, JournalMeta, ResumeInfo, RideSource};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use velo_core::activity::{Activity, NewActivity, Source, Sport};
use velo_core::ride::{RideState, Sample, Snapshot, Status};

/// Journal flush period.
pub const FLUSH_EVERY: Duration = Duration::from_secs(5);
/// Shorter rides (seconds of riding) are not saved.
pub const MIN_SAVE_S: usize = 60;

/// Journals of rides currently loaded (not offered for recovery).
static LIVE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn live() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_live(ride_id: &str) -> bool {
    live().as_ref().is_some_and(|s| s.contains(ride_id))
}

/// `ride:recorded` payload.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    pub activity: Option<Activity>,
    /// Why nothing was saved (too short, or an error).
    pub note: Option<String>,
    /// Maintenance tasks of the ride's bike that became due/overdue with it (D-38).
    pub alerts: Vec<velo_core::wear::TaskView>,
}

impl Recorded {
    /// A saved activity, with its maintenance alerts (best effort).
    pub fn saved(conn: &rusqlite::Connection, a: Activity, now_ms: i64) -> Self {
        let alerts = crate::wear::ride_alerts(conn, &a, now_ms, crate::wear::tz(None)).unwrap_or_else(|e| {
            log::warn!("maintenance alerts failed: {e}");
            Vec::new()
        });
        Recorded { activity: Some(a), note: None, alerts }
    }

    pub fn not_saved(note: String) -> Self {
        Recorded { activity: None, note: Some(note), alerts: Vec::new() }
    }
}

/// What the recorder should do after a tick.
#[derive(PartialEq, Debug)]
pub enum Step {
    Nothing,
    /// Journal `samples[from..]`.
    Flush { from: usize },
    /// The ride finished: save it.
    Finish,
}

/// Pure bookkeeping: when to flush and when to finish.
#[derive(Debug)]
pub struct Plan {
    pub meta: JournalMeta,
    started: bool,
    flushed: usize,
    last_flush: Option<Instant>,
    last_status: Status,
    done: bool,
}

impl Plan {
    pub fn new(meta: JournalMeta) -> Self {
        Self { meta, started: false, flushed: 0, last_flush: None, last_status: Status::Ready, done: false }
    }

    /// A continued ride: already started (the start time is kept) with `flushed`
    /// samples in the journal; new samples are appended after them.
    pub fn resumed(meta: JournalMeta, flushed: usize, now: Instant) -> Self {
        Self { meta, started: true, flushed, last_flush: Some(now), last_status: Status::Paused, done: false }
    }

    /// Update the metadata from the state and decide. `n` = samples recorded so far.
    pub fn step(&mut self, s: &RideState, n: usize, now: Instant, wall_ms: i64) -> Step {
        if self.done {
            return Step::Nothing;
        }
        if !self.started && s.status != Status::Ready {
            self.started = true;
            self.meta.start_time_ms = wall_ms - (s.total_s * 1000.0) as i64;
            self.last_flush = Some(now);
        }
        self.meta.duration_s = s.total_s.max(0.0).round() as u32;
        if let Some(r) = self.meta.resume.as_mut() {
            r.at = Snapshot::of(s);
        }
        let paused = matches!(s.status, Status::Paused | Status::AutoPaused) && s.status != self.last_status;
        self.last_status = s.status;
        if s.status == Status::Finished {
            self.done = true;
            return Step::Finish;
        }
        let due = self.last_flush.is_some_and(|t| now.saturating_duration_since(t) >= FLUSH_EVERY);
        if n > self.flushed && (due || paused) {
            let from = self.flushed;
            self.flushed = n;
            self.last_flush = Some(now);
            return Step::Flush { from };
        }
        Step::Nothing
    }
}

/// Build, store and write the FIT of a finished ride; clears its journal.
/// `Ok(None)` when the ride is too short (journal cleared too).
pub fn finalize(conn: &mut rusqlite::Connection, dir: &std::path::Path, meta: &JournalMeta, samples: &[Sample], now_ms: i64) -> storage::Result<Option<Activity>> {
    if samples.len() < MIN_SAVE_S {
        storage::journal_clear(conn, &meta.ride_id)?;
        return Ok(None);
    }
    let id = ulid::Ulid::generate().to_string();
    let mut a = Activity::from_samples(
        NewActivity {
            id: id.clone(),
            now_ms,
            start_time_ms: meta.start_time_ms,
            name: meta.name.clone(),
            source: Source::App,
            sport: Sport::IndoorCycling,
            workout_name: meta.workout_name.clone(),
            duration_s: meta.duration_s,
            ftp_w: Some(meta.ftp_w),
            planned_tss: meta.planned_tss,
            rpe: None,
            notes: None,
            bike_id: None,
            // HR anchors from the current rider settings (D-33: hrTSS, HR zones)
            hr: crate::settings::hr_profile(conn, now_ms),
            workout_id: meta.workout_id.clone(),
            session_id: meta.session_id.clone(),
        },
        samples,
    )
    .map_err(|e| e.to_string())?;
    // default bike for its ride type and date (D-38); best effort
    if let Err(e) = crate::wear::auto_assign(conn, &mut a, crate::wear::tz(None)) {
        log::warn!("cannot assign a bike: {e}");
    }
    let fit = velo_core::fit::encode_activity(&a, samples, meta.start_time_ms);
    storage::write_atomic(&storage::fit_path(dir, &id), &fit)?;
    storage::save_activity_and_clear_journal(conn, &a, &meta.ride_id)?;
    if let Some(wid) = &meta.workout_id {
        // best effort: the activity is saved either way
        if let Err(e) = crate::library::mark_ridden(conn, wid, a.start_time, now_ms) {
            log::warn!("cannot mark workout {wid} as ridden: {e}");
        }
    }
    Ok(Some(a))
}

pub fn too_short_note() -> String {
    format!("Rides under {} s are not saved.", MIN_SAVE_S)
}

/// The recorder of the loaded ride (owned by `ride::Active`).
pub struct Recorder {
    app: AppHandle,
    plan: Plan,
}

impl Recorder {
    /// `planned_tss` 0 or less = no plan (free ride). `source` and `workout_duration_s`
    /// go into the journal so the ride can be continued after a crash.
    pub fn new(app: AppHandle, name: &str, ftp_w: f64, planned_tss: f64, source: RideSource, workout_duration_s: f64) -> Self {
        let ride_id = ulid::Ulid::generate().to_string();
        live().get_or_insert_with(HashSet::new).insert(ride_id.clone());
        let planned = (planned_tss > 0.0).then_some(planned_tss);
        let name = if name.trim().is_empty() { "Ride".to_string() } else { name.trim().to_string() };
        let meta = JournalMeta {
            ride_id,
            start_time_ms: storage::now_ms(),
            workout_name: planned.map(|_| name.clone()),
            name,
            ftp_w,
            planned_tss: planned,
            duration_s: 0,
            resume: Some(ResumeInfo { source, workout_duration_s, at: Snapshot::default() }),
            workout_id: None,
            session_id: None,
        };
        Self { app, plan: Plan::new(meta) }
    }

    /// The library workout (its `lastRiddenAt` is set when the ride is saved) and the
    /// planned session this ride plays; both are stored on the saved activity.
    pub fn for_ride(mut self, workout_id: Option<String>, session_id: Option<String>) -> Self {
        self.plan.meta.workout_id = workout_id;
        self.plan.meta.session_id = session_id;
        self
    }

    /// Continue a journaled ride (same ride id, start time and journal); `flushed` =
    /// samples already in the journal.
    pub fn resume(app: AppHandle, meta: JournalMeta, flushed: usize) -> Self {
        live().get_or_insert_with(HashSet::new).insert(meta.ride_id.clone());
        Self { app, plan: Plan::resumed(meta, flushed, Instant::now()) }
    }

    /// Call after every engine tick/command with the new state and all samples so far.
    pub fn observe(&mut self, state: &RideState, samples: &[Sample]) {
        let now_ms = storage::now_ms();
        let step = self.plan.step(state, samples.len(), Instant::now(), now_ms);
        let Some(db) = self.app.try_state::<Db>() else { return };
        match step {
            Step::Nothing => {}
            Step::Flush { from } => {
                if let Err(e) = storage::journal_write(&mut db.conn(), &self.plan.meta, from, &samples[from..], now_ms) {
                    log::warn!("ride journal flush failed: {e}");
                }
            }
            Step::Finish => {
                let mut conn = db.conn();
                let r = finalize(&mut conn, db.dir(), &self.plan.meta, samples, now_ms);
                let payload = match r {
                    Ok(Some(a)) => {
                        log::info!("activity {} saved ({} s)", a.id, a.moving_s);
                        Recorded::saved(&conn, a, now_ms)
                    }
                    Ok(None) => Recorded::not_saved(too_short_note()),
                    Err(e) => {
                        log::error!("saving the activity failed: {e}");
                        Recorded::not_saved(format!("Could not save the ride: {e}"))
                    }
                };
                drop(conn);
                let _ = self.app.emit("ride:recorded", &payload);
            }
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(s) = live().as_mut() {
            s.remove(&self.plan.meta.ride_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{meta, rider, samples, TempDir};
    use velo_core::program::Program;
    use velo_core::ride::{Command, Inputs, RideConfig, RideEngine};
    use velo_core::workout::{Block, Workout};

    fn engine() -> RideEngine<velo_core::workout::Timeline> {
        let w = Workout { name: "T".into(), blocks: vec![Block::free_ride(600)], ..Default::default() };
        let t = w.timeline();
        assert!(t.duration_s() > 0.0);
        RideEngine::new(t, RideConfig::default())
    }

    fn state_with(e: &mut RideEngine<velo_core::workout::Timeline>, cmd: Command, ms: u64) -> RideState {
        e.apply(cmd, ms).state
    }

    #[test]
    fn plan_flushes_every_5s_on_pause_and_finishes_once() {
        let mut e = engine();
        let t0 = Instant::now();
        let mut p = Plan::new(meta("r"));
        let ready = e.tick(0, &Inputs::default()).state;
        assert_eq!(p.step(&ready, 0, t0, 10_000), Step::Nothing);
        let running = state_with(&mut e, Command::Start, 0);
        assert_eq!(p.step(&running, 0, t0, 10_000), Step::Nothing);
        assert_eq!(p.meta.start_time_ms, 10_000);
        assert_eq!(p.step(&running, 3, t0 + Duration::from_secs(3), 0), Step::Nothing);
        assert_eq!(p.step(&running, 5, t0 + Duration::from_secs(5), 0), Step::Flush { from: 0 });
        assert_eq!(p.step(&running, 6, t0 + Duration::from_secs(6), 0), Step::Nothing);
        // nothing new: no flush even when due
        assert_eq!(p.step(&running, 5, t0 + Duration::from_secs(20), 0), Step::Nothing);
        let paused = state_with(&mut e, Command::Pause, 7000);
        assert_eq!(p.step(&paused, 7, t0 + Duration::from_secs(7), 0), Step::Flush { from: 5 });
        assert_eq!(p.step(&paused, 7, t0 + Duration::from_secs(8), 0), Step::Nothing);
        let finished = state_with(&mut e, Command::Stop, 9000);
        assert_eq!(finished.status, Status::Finished);
        assert_eq!(p.step(&finished, 7, t0 + Duration::from_secs(9), 0), Step::Finish);
        assert_eq!(p.step(&finished, 7, t0 + Duration::from_secs(10), 0), Step::Nothing);
    }

    #[test]
    fn finalize_saves_activity_fit_and_clears_journal() {
        let dir = TempDir::new();
        let mut c = storage::open_in_memory().unwrap();
        let mut m = meta("r1");
        m.duration_s = 130;
        let s = samples(120);
        storage::journal_write(&mut c, &m, 0, &s, 1).unwrap();

        // recovery path: rebuild from the journal
        let meta2 = storage::journal_meta(&c, "r1").unwrap().unwrap();
        let journaled = storage::journal_samples(&c, "r1").unwrap();
        let a = finalize(&mut c, &dir, &meta2, &journaled, 42).unwrap().unwrap();
        assert_eq!(a.moving_s, 120);
        assert_eq!(a.duration_s, 130);
        assert_eq!(a.start_time, m.start_time_ms);
        assert_eq!(a.updated_at, 42);
        assert_eq!(a.workout_name.as_deref(), Some("SST"));
        assert_eq!(a.planned_tss, Some(60.0));
        assert!(a.np_w.is_some() && a.tss.is_some());
        assert_eq!(a.id.len(), 26, "ULID");
        assert!(storage::journal_pending(&c).unwrap().is_empty());
        assert_eq!(storage::get::<Activity>(&c, &a.id).unwrap(), Some(a.clone()));
        let fit = std::fs::read(storage::fit_path(&dir, &a.id)).unwrap();
        assert_eq!(&fit[8..12], b".FIT");
    }

    #[test]
    fn workout_and_session_ids_survive_the_journal() {
        let dir = TempDir::new();
        let mut c = storage::open_in_memory().unwrap();
        let m = JournalMeta { workout_id: Some("W1".into()), session_id: Some("S1".into()), ..meta("r1") };
        let s = samples(90);
        storage::journal_write(&mut c, &m, 0, &s, 1).unwrap();
        let back = storage::journal_meta(&c, "r1").unwrap().unwrap();
        assert_eq!(back, m);
        let j = serde_json::to_value(&m).unwrap();
        assert_eq!((&j["workoutId"], &j["sessionId"]), (&"W1".into(), &"S1".into()));
        let a = finalize(&mut c, &dir, &back, &s, 2).unwrap().unwrap();
        assert_eq!(a.workout_id.as_deref(), Some("W1"));
        assert_eq!(a.session_id.as_deref(), Some("S1"));
    }

    #[test]
    fn finalize_uses_the_rider_hr_profile() {
        let dir = TempDir::new();
        let mut c = storage::open_in_memory().unwrap();
        let s = samples(120);
        let a = finalize(&mut c, &dir, &meta("r1"), &s, 1).unwrap().unwrap();
        assert_eq!(a.analysis.unwrap().hr_tss, None, "no HR profile without rider HR data");
        let rider = storage::RiderSettings { max_hr: Some(190), resting_hr: Some(50), lthr_bpm: Some(170), ..rider(250.0) };
        storage::put(&c, &rider).unwrap();
        let a = finalize(&mut c, &dir, &meta("r2"), &s, 2).unwrap().unwrap();
        assert!(a.analysis.unwrap().hr_tss.is_some_and(|t| t > 0.0));
    }

    #[test]
    fn short_rides_are_discarded() {
        let dir = TempDir::new();
        let mut c = storage::open_in_memory().unwrap();
        let s = samples(59);
        storage::journal_write(&mut c, &meta("r"), 0, &s, 1).unwrap();
        assert_eq!(finalize(&mut c, &dir, &meta("r"), &s, 1).unwrap(), None);
        assert!(storage::journal_pending(&c).unwrap().is_empty());
        assert!(storage::list::<Activity>(&c).unwrap().is_empty());
        assert!(std::fs::read_dir(&*dir).unwrap().next().is_none(), "no FIT file");
        // never started: nothing at all
        assert_eq!(finalize(&mut c, &dir, &meta("x"), &[], 1).unwrap(), None);
    }
}
