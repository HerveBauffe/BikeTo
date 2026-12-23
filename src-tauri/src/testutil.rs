//! Fixtures shared by the tests. They hold plain base values: a test that cares about a
//! field sets it itself (struct update, or on the returned value).

use crate::storage::{self, Db, JournalMeta, RiderSettings};
use std::path::{Path, PathBuf};
use velo_core::activity::{Activity, NewActivity, Source, Sport};
use velo_core::analytics::Day;
use velo_core::plan::{DaySlot, PlanLength, PlanRequest, PlanStyle, PlannedSession, Role, SessionKind};
use velo_core::profile::Goal;
use velo_core::ride::Sample;
use velo_core::threshold::{Metric, Threshold, ThresholdSource};
use velo_core::wear::{Bike, BikeKind};

/// 2026-11-21 18:05:30 UTC, a Saturday.
pub const NOW: i64 = 1_795_284_330_000;
pub const TZ: i32 = 60;
pub const HOUR: i64 = 3_600_000;
pub const DAY_MS: i64 = 24 * HOUR;

pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

// ---------------------------------------------------------------------------
// Storage

/// A new directory, deleted with everything in it at the end of the test.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("biketo-test-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An in-memory [`Db`] with its own data directory.
pub struct TestDb {
    db: Db,
    _dir: TempDir,
}

impl std::ops::Deref for TestDb {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

pub fn test_db() -> TestDb {
    let dir = TempDir::new();
    TestDb { db: Db::new(storage::open_in_memory().unwrap(), dir.to_path_buf()), _dir: dir }
}

/// The stored activity `id`, deleted or not. Takes the `Db` and not its connection: two
/// calls in one statement would otherwise wait for each other's lock.
pub fn stored(db: &Db, id: &str) -> Activity {
    storage::get(&db.conn(), id).unwrap().unwrap()
}

/// Store an activity and its FIT file.
pub fn store_with_fit(db: &Db, a: &Activity) {
    storage::put(&db.conn(), a).unwrap();
    storage::write_atomic(&storage::fit_path(db.dir(), &a.id), &fit(a)).unwrap();
}

// ---------------------------------------------------------------------------
// Rides

/// One second at 200 W, 90 rpm, 140 bpm.
pub fn sample(t: u32) -> Sample {
    Sample {
        t_s: t,
        power_w: Some(200.0),
        cadence_rpm: Some(90.0),
        hr_bpm: Some(140),
        speed_kmh: Some(30.0),
        target_w: Some(200),
        segment: Some(0),
    }
}

pub fn samples(n: u32) -> Vec<Sample> {
    (0..n).map(sample).collect()
}

pub fn new_activity(id: &str, sport: Sport, source: Source, start_time_ms: i64) -> NewActivity {
    NewActivity {
        id: id.into(),
        now_ms: 1,
        start_time_ms,
        name: id.into(),
        source,
        sport,
        workout_name: None,
        duration_s: 120,
        ftp_w: Some(250.0),
        planned_tss: None,
        rpe: None,
        notes: None,
        bike_id: None,
        hr: None,
        workout_id: None,
        session_id: None,
    }
}

/// A 2-minute activity at 200 W with an FTP of 250 W, last updated at 1.
pub fn activity(id: &str, sport: Sport, source: Source, start_time_ms: i64) -> Activity {
    Activity::from_samples(new_activity(id, sport, source, start_time_ms), &samples(120)).unwrap()
}

/// The FIT file of a 2-minute activity.
pub fn fit(a: &Activity) -> Vec<u8> {
    velo_core::fit::encode_activity(a, &samples(120), a.start_time)
}

/// The journal of a ride of "SST", with nothing to resume it.
pub fn meta(ride_id: &str) -> JournalMeta {
    JournalMeta {
        ride_id: ride_id.into(),
        start_time_ms: 1_800_000_000_000,
        name: "SST".into(),
        workout_name: Some("SST".into()),
        ftp_w: 200.0,
        planned_tss: Some(60.0),
        duration_s: 0,
        resume: None,
        workout_id: None,
        session_id: None,
    }
}

// ---------------------------------------------------------------------------
// Rider, bikes and plan

/// The rider's record: 70 kg, no heart rate data.
pub fn rider(ftp_w: f64) -> RiderSettings {
    RiderSettings {
        updated_at: 1,
        ftp_w,
        weight_kg: 70.0,
        max_hr: None,
        resting_hr: None,
        birth_year: None,
        lthr_bpm: None,
        hr_zones: None,
    }
}

/// A manual FTP entry of the threshold history.
pub fn ftp_entry(id: &str, value: f64, from: Day) -> Threshold {
    Threshold {
        id: id.into(),
        updated_at: 1,
        deleted: false,
        metric: Metric::Ftp,
        value,
        from,
        source: ThresholdSource::Manual,
    }
}

pub fn bike(id: &str) -> Bike {
    Bike {
        id: id.into(),
        updated_at: 1,
        deleted: false,
        created_at: 1,
        name: id.into(),
        kind: BikeKind::Road,
        notes: None,
        start_km: 0.0,
        start_hours: 0.0,
        defaults: vec![],
        retired_at: None,
        garmin_gear: vec![],
    }
}

/// An easy hour on `date`, outside any plan.
pub fn session(id: &str, date: Day, kind: SessionKind) -> PlannedSession {
    PlannedSession {
        id: id.into(),
        updated_at: 10,
        deleted: false,
        plan_id: None,
        date,
        planned_date: date,
        role: Role::Easy,
        kind,
        title: format!("Session {id}"),
        duration_min: 60,
        target_tss: 50.0,
        intensity: 2,
        workout: None,
        format_id: None,
        skipped: false,
        activity_id: None,
        eased_from: None,
        pinned: false,
        auto_note: None,
        for_event: None,
        asked_tss: None,
        refused: Vec::new(),
        feedback: None,
    }
}

pub fn endurance() -> SessionKind {
    SessionKind::Workout { workout_kind: velo_core::generator::WorkoutKind::Endurance }
}

pub fn slot(minutes: u32) -> DaySlot {
    DaySlot { ride: minutes > 0, minutes }
}

/// Tue 60, Thu 75, Sat 90, Sun 120 min.
pub fn plan_request(start: Day, weeks: u32) -> PlanRequest {
    PlanRequest {
        start,
        length: PlanLength::Weeks { weeks },
        goal: Goal::RaiseFtp,
        style: PlanStyle::SweetSpot,
        ftp_tests: false,
        grid: [slot(0), slot(60), slot(0), slot(75), slot(0), slot(90), slot(120)],
        seed: 7,
        current_hours: None,
        rest_days: None,
        events: Vec::new(),
    }
}
