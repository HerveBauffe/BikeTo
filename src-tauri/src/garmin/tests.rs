//! The sync run against a fake Garmin (`velo_sync::garmin::fake::FakeSource`).

use super::*;
use crate::testutil::{self, activity, block_on, endurance, ftp_entry, store_with_fit, stored, test_db, TestDb, DAY_MS, HOUR, NOW, TZ};
use serde_json::json;
use velo_core::activity::Sport;
use velo_core::threshold::Threshold;
use velo_core::workout::{Block, Workout};
use velo_sync::garmin::fake::FakeSource;
use velo_sync::garmin::{Error, GarminThresholds, WeighIn};

/// The rider's device and the Garmin account it syncs with.
struct World {
    db: TestDb,
    rides: Rides,
    src: FakeSource,
    st: GarminState,
    /// The last progress a history import reported.
    progress: Option<HistoryProgress>,
}

impl World {
    /// A rider (250 W, 70 kg) who connects now, nothing on either side.
    fn new() -> World {
        let db = test_db();
        storage::save_rider_settings(&db.conn(), 250.0, 70.0, 1).unwrap();
        World { db, rides: Rides::default(), src: FakeSource::default(), st: GarminState::new(NOW), progress: None }
    }

    fn sync(&mut self, now: i64) -> SyncReport {
        block_on(run(&mut self.src, &self.db, &self.rides, &mut self.st, now, TZ))
    }

    /// One history import, never interrupted.
    fn history(&mut self) -> std::result::Result<(), Stop> {
        self.history_until(|_| None)
    }

    fn history_until(&mut self, stop: impl Fn(&Db) -> Option<String>) -> std::result::Result<(), Stop> {
        let mut report = SyncReport::default();
        let World { db, src, st, progress, .. } = self;
        block_on(pull_history(src, db, st, &mut report, NOW, TZ, std::time::Duration::ZERO, || stop(db), |p| *progress = Some(p)))
    }

    /// One gear step: its result and the report.
    fn gear(&mut self) -> (std::result::Result<(), Stop>, SyncReport) {
        let mut report = SyncReport::default();
        let r = block_on(gear(&mut self.src, &self.db, &mut self.st, &mut report, NOW + 5));
        (r, report)
    }

    /// How often the calendar or the pull called `name` on Garmin.
    fn calls(&self, name: &str) -> usize {
        self.src.calls.iter().filter(|c| c.split(' ').next() == Some(name)).count()
    }
}

/// A server error.
fn http(status: u16) -> Error {
    Error::Http { status, message: String::new() }
}

fn fit(sport: Sport, start: i64) -> Vec<u8> {
    testutil::fit(&activity("x", sport, Source::App, start))
}

fn remote(id: i64, key: &str, start: i64) -> RemoteActivity {
    RemoteActivity { id, name: format!("G{id}"), type_key: key.into(), start_ms: start, duration_s: 3600, distance_m: None, rpe: None, manual: false }
}

fn today() -> Day {
    Day::of_ms(NOW, TZ)
}

fn session(id: &str, offset: i32, kind: SessionKind) -> PlannedSession {
    PlannedSession { role: Role::Key, target_tss: 72.4, intensity: 3, ..testutil::session(id, today().shift(offset), kind) }
}

fn entries(db: &Db) -> Vec<Threshold> {
    storage::list::<Threshold>(&db.conn()).unwrap()
}

fn links(db: &Db) -> Vec<GarminLink> {
    storage::list_all::<GarminLink>(&db.conn()).unwrap()
}

/// A connected rider (250 W, 70 kg) with local activities, Garmin activities, a weigh-in,
/// today's readiness and planned sessions.
fn setup() -> World {
    let mut g = World::new();
    g.st = GarminState::new(NOW - 10 * DAY_MS);

    // local
    store_with_fit(&g.db, &activity("app1", Sport::IndoorCycling, Source::App, NOW - 2 * DAY_MS));
    store_with_fit(&g.db, &activity("oldapp", Sport::IndoorCycling, Source::App, NOW - 20 * DAY_MS)); // before connecting
    store_with_fit(&g.db, &activity("imp", Sport::IndoorCycling, Source::FitImport, NOW - 5 * DAY_MS + 60_000));

    // Garmin, newest first
    let src = &mut g.src;
    let mut r1 = remote(501, "indoor_cycling", NOW - DAY_MS);
    r1.name = "Zwift: Watopia".into();
    r1.rpe = Some(6);
    let mut r2 = remote(502, "virtual_ride", NOW - 5 * DAY_MS);
    r2.rpe = Some(7);
    let mut r3 = remote(503, "running", NOW - 6 * DAY_MS);
    r3.manual = true;
    let r4 = remote(504, "road_biking", NOW - 200 * DAY_MS); // before pullFrom
    src.fits.insert(501, fit(Sport::IndoorCycling, r1.start_ms));
    src.fits.insert(504, fit(Sport::Cycling, r4.start_ms));
    src.activities = vec![r1, r2, r3, r4];
    src.weights = vec![
        WeighIn { day: today().shift(-3).to_string(), at_ms: NOW - 3 * DAY_MS, kg: 69.0 },
        WeighIn { day: today().shift(-1).to_string(), at_ms: NOW - DAY_MS, kg: 68.4 },
    ];
    src.readiness.insert(today().to_string(), Readiness { day: today().to_string(), score: 25, level: "LOW".into() });

    // sessions
    let mut s1 = session("s1", 2, endurance());
    s1.workout = Some(Workout { name: "E".into(), blocks: vec![Block::steady(3600, 0.65)], ..Default::default() });
    let skipped = PlannedSession { skipped: true, ..session("s4", 5, endurance()) };
    let group = velo_core::plan::group_ride("g1".into(), 10, today().shift(3), "Club".into(), 120, velo_core::plan::GroupFeel::Hard);
    for s in [
        s1,
        session("s2", 3, SessionKind::Library { workout_id: "gone".into() }),
        session("s3", 4, SessionKind::Event),
        skipped,
        session("s5", 20, endurance()),
        session("s6", -1, endurance()),
        session("s7", 6, SessionKind::FtpTest),
        group,
    ] {
        storage::put(&g.db.conn(), &s).unwrap();
    }
    g
}

#[test]
fn first_run_then_nothing_to_do() {
    let mut g = setup();
    let r = g.sync(NOW);
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(
        (r.imported, r.linked, r.rpe_set, r.weight_kg, r.calendar),
        (1, 1, 1, Some(68.4), CalendarCounts { created: 3, updated: 0, removed: 0, orphans: 0 })
    );
    assert_eq!(r.at, NOW);

    // 1. pull
    let pulled: Vec<Activity> = storage::list::<Activity>(&g.db.conn()).unwrap().into_iter().filter(|a| a.source == Source::Garmin).collect();
    assert_eq!(pulled.len(), 1, "the manual run and the one before pullFrom are not imported");
    let p = &pulled[0];
    assert_eq!((p.garmin_id, p.name.as_str(), p.rpe, p.start_time), (Some(501), "Zwift: Watopia", Some(6), NOW - DAY_MS));
    assert_eq!(p.ftp_w, Some(250.0));
    assert!(storage::fit_path(g.db.dir(), &p.id).exists());
    let imp = stored(&g.db, "imp");
    assert_eq!((imp.garmin_id, imp.rpe, imp.source), (Some(502), Some(7), Source::FitImport), "linked, local data wins");
    assert!(imp.updated_at > 1);
    assert_eq!(g.st.newest_pulled, Some(NOW - DAY_MS));
    assert_eq!(g.calls("fit"), 1);
    assert_eq!(stored(&g.db, "app1").garmin_id, None, "BikeTo rides are never uploaded");
    assert_eq!(stored(&g.db, "oldapp").garmin_id, None);

    // 2. weight
    let rider = storage::rider_settings(&g.db.conn()).unwrap().unwrap();
    assert_eq!((rider.weight_kg, rider.ftp_w), (68.4, 250.0));
    assert_eq!(g.st.last_weight_at, Some(NOW - DAY_MS));

    // 4. calendar: s1 (workout), s2 (library workout gone: open), s7 (FTP test)
    let l = links(&g.db);
    let mut ids: Vec<&str> = l.iter().map(|l| l.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["s1", "s2", "s7"]);
    assert_eq!(g.src.workouts.len(), 3);
    assert_eq!(g.src.schedules.len(), 3);
    let s1 = l.iter().find(|l| l.id == "s1").unwrap();
    assert_eq!(s1.date, today().shift(2).to_string());
    assert_eq!(g.src.schedules[&s1.schedule_id.unwrap()], (s1.workout_id, s1.date.clone()));
    let body = &g.src.workouts[&s1.workout_id];
    assert_eq!(body["workoutName"], "Session s1");
    assert_eq!(
        body["description"],
        "BikeTo · Key · 72 TSS. Managed by BikeTo: changes made in Garmin Connect are overwritten."
    );
    let step = &body["workoutSegments"][0]["workoutSteps"][0];
    assert_eq!((step["targetValueOne"].clone(), step["targetValueTwo"].clone()), (json!(150), json!(175)), "watts at 250 W, ±5 % FTP");
    let s2 = l.iter().find(|l| l.id == "s2").unwrap();
    assert_eq!(g.src.workouts[&s2.workout_id]["workoutSegments"][0]["workoutSteps"][0]["endConditionValue"], 3600);

    // 5. readiness
    assert_eq!(g.st.readiness.as_ref().map(|r| (r.score, r.level.as_str())), Some((25, "LOW")));
    assert_eq!((g.st.last_sync_at, g.st.auth_expired), (Some(NOW), false));
    assert_eq!(g.st.last_result.as_ref(), Some(&r));

    // a second run: nothing new
    g.src.calls.clear();
    let r2 = g.sync(NOW + HOUR);
    assert_eq!(r2.errors, Vec::<String>::new());
    assert_eq!(
        (r2.imported, r2.linked, r2.rpe_set, r2.weight_kg, r2.calendar),
        (0, 0, 0, None, CalendarCounts::default())
    );
    for name in ["fit", "create_workout", "update_workout", "schedule", "unschedule", "delete_workout"] {
        assert_eq!(g.calls(name), 0, "{name}");
    }
}

#[test]
fn calendar_follows_the_plan() {
    let mut g = setup();
    g.sync(NOW);
    let before = links(&g.db);
    let link = |id: &str| before.iter().find(|l| l.id == id).unwrap().clone();

    // skip s1, move s2, raise the FTP (s7 changes; s2 is an open step, FTP-free)
    let mut s1 = crate::plan::get_session(&g.db.conn(), "s1").unwrap();
    s1.skipped = true;
    s1.updated_at = 20;
    let mut s2 = crate::plan::get_session(&g.db.conn(), "s2").unwrap();
    s2.date = today().shift(7);
    s2.updated_at = 20;
    storage::put(&g.db.conn(), &s1).unwrap();
    storage::put(&g.db.conn(), &s2).unwrap();
    storage::save_rider_settings(&g.db.conn(), 260.0, 68.4, NOW + 1).unwrap();

    g.src.calls.clear();
    let r = g.sync(NOW + HOUR);
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(r.calendar, CalendarCounts { created: 0, updated: 2, removed: 1, orphans: 0 });
    let order: Vec<&str> = g
        .src
        .calls
        .iter()
        .map(String::as_str)
        .filter(|c| ["create", "update", "schedule", "unschedule", "delete"].iter().any(|p| c.starts_with(p)))
        .collect();
    let (l1, l2, l7) = (link("s1"), link("s2"), link("s7"));
    assert_eq!(
        order,
        [
            format!("unschedule {}", l1.schedule_id.unwrap()),
            format!("delete_workout {}", l1.workout_id),
            format!("update_workout {}", l7.workout_id),
            format!("unschedule {}", l2.schedule_id.unwrap()),
            format!("schedule {} {}", l2.workout_id, today().shift(7)),
        ],
        "removes first, then updates and moves (by session date)"
    );
    let after = links(&g.db);
    let a = |id: &str| after.iter().find(|l| l.id == id).unwrap().clone();
    assert!(a("s1").deleted, "tombstoned link");
    assert_eq!((a("s2").date, a("s2").hash.clone()), (today().shift(7).to_string(), l2.hash.clone()));
    assert_ne!(a("s7").hash, l7.hash);
    assert_eq!(a("s7").schedule_id, l7.schedule_id, "same date: schedule kept");
    assert_eq!(g.src.workouts.len(), 2);

    // the rider deleted s7's workout in Garmin Connect, and the plan changes it: created again
    g.src.workouts.remove(&l7.workout_id);
    g.src.schedules.retain(|_, (w, _)| *w != l7.workout_id);
    storage::save_rider_settings(&g.db.conn(), 270.0, 68.4, NOW + 2).unwrap();
    let r = g.sync(NOW + 2 * HOUR);
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(r.calendar.updated, 1);
    let s7 = links(&g.db).into_iter().find(|l| l.id == "s7").unwrap();
    assert_ne!(s7.workout_id, l7.workout_id);
    assert!(g.src.workouts.contains_key(&s7.workout_id));
    assert_eq!(g.src.schedules[&s7.schedule_id.unwrap()].1, today().shift(6).to_string());

    // a session done today... and time passing: links in the past stay
    let r = g.sync(NOW + 30 * DAY_MS);
    assert_eq!(r.calendar.removed, 0, "past sessions are left alone");

    // calendar off: nothing touched
    g.st.push_calendar = false;
    g.src.calls.clear();
    s2.deleted = true;
    s2.updated_at = 50;
    storage::put(&g.db.conn(), &s2).unwrap();
    g.sync(NOW + 3 * HOUR);
    assert_eq!(g.calls("delete_workout") + g.calls("unschedule"), 0);
}

#[test]
fn schedule_failure_keeps_the_link() {
    let mut g = setup();
    g.src.fail.insert("schedule", http(500));
    let r = g.sync(NOW);
    assert_eq!(r.calendar.created, 0);
    assert_eq!(r.errors.len(), 3);
    assert!(r.errors[0].starts_with("Calendar: session on "), "{:?}", r.errors);
    assert!(links(&g.db).iter().all(|l| l.schedule_id.is_none()));
    assert_eq!(g.src.workouts.len(), 3, "created once");
    g.src.fail.clear();
    let r = g.sync(NOW + HOUR);
    assert_eq!((r.calendar.updated, r.calendar.created), (3, 0), "scheduled on the next run");
    assert_eq!(g.src.workouts.len(), 3);
    assert!(links(&g.db).iter().all(|l| l.schedule_id.is_some()));
}

#[test]
fn orphan_sweep_deletes_only_unlinked_biketo_workouts() {
    let mut g = setup();
    g.sync(NOW);
    let kept: Vec<i64> = links(&g.db).iter().map(|l| l.workout_id).collect();
    assert_eq!(kept.len(), 3);

    // a wipe lost the links of earlier pushes: their workouts are still in Garmin
    let mark = "BikeTo · Key · 80 TSS. Managed by BikeTo: changes made in Garmin Connect are overwritten.";
    g.src.workouts.insert(1, json!({ "workoutName": "Old s1", "description": mark }));
    g.src.workouts.insert(2, json!({ "workoutName": "Old s2", "description": mark }));
    g.src.schedules.insert(3, (1, today().shift(2).to_string()));
    g.src.workouts.insert(4, json!({ "workoutName": "Mine", "description": "Threshold, by hand" }));
    g.src.workouts.insert(5, json!({ "workoutName": "No description" }));
    // and a fresh session to create in the same run
    storage::put(&g.db.conn(), &session("s8", 1, endurance())).unwrap();

    g.src.calls.clear();
    let r = g.sync(NOW + HOUR);
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!((r.calendar.created, r.calendar.orphans), (1, 2));
    assert_eq!(g.calls("delete_workout"), 2);
    assert!(!g.src.workouts.contains_key(&1) && !g.src.workouts.contains_key(&2), "orphans deleted");
    assert!(!g.src.schedules.contains_key(&3), "with their calendar entries");
    assert!(g.src.workouts.contains_key(&4) && g.src.workouts.contains_key(&5), "workouts without the mark are kept");
    for id in &kept {
        assert!(g.src.workouts.contains_key(id), "linked workout {id} kept");
    }
    let s8 = links(&g.db).into_iter().find(|l| l.id == "s8").unwrap();
    assert!(g.src.workouts.contains_key(&s8.workout_id), "created in this run, kept");

    // listing or deleting failing does not fail the run
    g.src.workouts.insert(6, json!({ "workoutName": "Old", "description": mark }));
    g.src.fail.insert("delete_workout", http(500));
    let r = g.sync(NOW + 2 * HOUR);
    assert_eq!((r.errors.len(), r.calendar.orphans), (0, 0));
    g.src.fail.clear();
    g.src.fail.insert("workouts", http(500));
    let r = g.sync(NOW + 3 * HOUR);
    assert_eq!((r.errors.len(), r.calendar.orphans), (0, 0));
    assert!(g.src.workouts.contains_key(&6));
    g.src.fail.clear();
    let r = g.sync(NOW + 4 * HOUR);
    assert_eq!(r.calendar.orphans, 1);
}

#[test]
fn auth_error_stops_the_run() {
    let mut g = setup();
    g.src.fail.insert("activities", Error::Auth("Garmin sign-in expired, please connect again".into()));
    let r = g.sync(NOW);
    assert_eq!(r.errors, ["Garmin sign-in expired, please connect again"]);
    assert!(g.st.auth_expired);
    assert_eq!(g.src.calls, ["activities 0"], "nothing after the auth error");
    assert_eq!(g.st.last_sync_at, Some(NOW));

    // an auth error in the middle (weight) also stops
    g.src.fail.clear();
    g.src.fail.insert("weights", Error::Auth("expired".into()));
    g.src.calls.clear();
    let r = g.sync(NOW);
    assert_eq!(r.imported, 1);
    assert_eq!(r.errors, ["expired"]);
    assert_eq!(g.calls("create_workout"), 0, "nothing after the auth error");

    g.src.fail.clear();
    let r = g.sync(NOW);
    assert!(r.errors.is_empty() && !g.st.auth_expired, "{:?}", r.errors);
}

#[test]
fn other_errors_are_collected_and_the_run_goes_on() {
    let mut g = setup();
    g.src.fail.insert("weights", Error::Net("timeout".into()));
    g.src.fail.insert("readiness", http(503));
    g.src.fits.remove(&501); // download fails
    let r = g.sync(NOW);
    assert_eq!(
        r.errors,
        [
            format!("Pull: Zwift: Watopia ({}): Garmin error (404): not found", today().shift(-1)),
            "Weight: Network error: timeout".to_string(),
            "Readiness: Garmin error (503)".to_string(),
        ]
    );
    assert_eq!((r.linked, r.calendar.created), (1, 3));
    assert_eq!(g.st.newest_pulled, None, "a failed download is retried: the window stays");
    assert!(!g.st.auth_expired);
}

#[test]
fn pull_pages_back_to_the_cut_off() {
    let mut g = World::new();
    g.st = GarminState::new(NOW - 10 * DAY_MS);
    g.st.newest_pulled = Some(NOW - 3 * DAY_MS); // cut-off NOW − 5 days
    g.st.push_calendar = false;
    // 60 manual activities (no download), one per hour, then an older one with a file
    g.src.activities = (0..60).map(|i| RemoteActivity { manual: true, ..remote(100 + i, "walking", NOW - i * HOUR) }).collect();
    g.src.activities.push(remote(900, "indoor_cycling", NOW - 6 * DAY_MS));
    g.src.fits.insert(900, fit(Sport::IndoorCycling, NOW - 6 * DAY_MS));
    let r = g.sync(NOW);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(g.src.calls.iter().filter(|c| c.starts_with("activities")).collect::<Vec<_>>(), ["activities 0", "activities 50"]);
    assert_eq!(r.imported, 0, "older than the cut-off");
    assert_eq!(g.st.newest_pulled, Some(NOW));
}

#[test]
fn weight_without_rider_settings_and_unchanged_weight() {
    let mut g = World { db: test_db(), ..World::new() };
    g.st.push_calendar = false;
    g.src.weights = vec![WeighIn { day: today().to_string(), at_ms: NOW - HOUR, kg: 66.0 }];
    let r = g.sync(NOW);
    assert_eq!(r.weight_kg, Some(66.0));
    let rider = storage::rider_settings(&g.db.conn()).unwrap().unwrap();
    assert_eq!((rider.weight_kg, rider.ftp_w), (66.0, g.rides.ftp_w()));
    // a newer weigh-in with the same weight: nothing written, but remembered
    g.src.weights.push(WeighIn { day: today().to_string(), at_ms: NOW, kg: 66.0 });
    let r = g.sync(NOW + HOUR);
    assert_eq!(r.weight_kg, None);
    assert_eq!(g.st.last_weight_at, Some(NOW));
    assert_eq!(storage::rider_settings(&g.db.conn()).unwrap().unwrap().updated_at, rider.updated_at);
}

#[test]
fn garmin_thresholds_become_dated_entries_and_reanalyse_only_what_changes() {
    let mut g = World::new();
    g.st.push_calendar = false;
    store_with_fit(&g.db, &activity("old", Sport::Cycling, Source::Garmin, NOW - 10 * DAY_MS));
    store_with_fit(&g.db, &activity("new", Sport::Cycling, Source::Garmin, NOW - HOUR));
    crate::thresholds::migrate(&g.db, NOW, TZ);
    let (old, new) = (stored(&g.db, "old"), stored(&g.db, "new"));
    let n0 = entries(&g.db).len();

    // equal to today's value, an insane one and a missing one: nothing written
    g.src.thresholds = GarminThresholds { ftp_w: Some(250.0), max_hr: Some(20), lthr_bpm: None, ..Default::default() };
    let r = g.sync(NOW);
    assert!(r.thresholds.is_empty() && r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(entries(&g.db).len(), n0);

    // a differing FTP, dated by Garmin: a garmin entry, only the rides from that day on are rewritten
    let day = Day::of_ms(NOW - 2 * DAY_MS, TZ);
    g.src.thresholds = GarminThresholds { ftp_w: Some(290.0), ftp_day: Some(day.to_string()), ..Default::default() };
    let r = g.sync(NOW);
    assert_eq!(r.thresholds, ["FTP 290 W from Garmin"]);
    // the step only reports what to re-analyse; the caller does it in the background (analytics:changed)
    assert_eq!(r.impacted, ["new".to_string()].into(), "only the rides from that day on");
    assert_eq!(crate::analytics::reanalyze(&g.db, NOW, crate::analytics::Scope::Ids(r.impacted.clone()), true, TZ), 1);
    let e = entries(&g.db).into_iter().find(|e| e.metric == Metric::Ftp && e.value == 290.0).unwrap();
    assert_eq!((e.source, e.from), (ThresholdSource::Garmin, day));
    let new_now = stored(&g.db, "new");
    assert_eq!(new_now.ftp_w, Some(290.0));
    assert!(new_now.updated_at > new.updated_at);
    assert_eq!(stored(&g.db, "old"), old, "the past keeps its FTP");
    assert_eq!(storage::rider_settings(&g.db.conn()).unwrap().unwrap().ftp_w, 290.0);

    // a first max HR: the earliest value extends backwards, so every ride with HR is re-analysed
    g.src.thresholds.max_hr = Some(193);
    let r = g.sync(NOW);
    assert_eq!(r.thresholds, ["Max HR 193 bpm from Garmin"]);
    assert!(r.impacted.contains("old") && r.impacted.contains("new"), "the first max HR extends backwards");
    assert_eq!(storage::rider_settings(&g.db.conn()).unwrap().unwrap().max_hr, Some(193));

    // the same answer again: nothing new
    let n = entries(&g.db).len();
    assert!(g.sync(NOW + HOUR).thresholds.is_empty());
    assert_eq!(entries(&g.db).len(), n);

    // a failing endpoint (not auth) never fails the run
    g.src.fail.insert("thresholds", Error::Net("down".into()));
    let r = g.sync(NOW + 2 * HOUR);
    assert!(r.errors.is_empty());
}

#[test]
fn garmin_never_replaces_a_manual_entry_of_the_same_day_nor_breaks_hr_cross_checks() {
    let mut g = World::new();
    g.st.push_calendar = false;
    store_with_fit(&g.db, &activity("a", Sport::Cycling, Source::Garmin, NOW - HOUR));
    crate::thresholds::migrate(&g.db, NOW, TZ);
    let today = Day::of_ms(NOW, TZ);
    // a manual FTP entry dated today: Garmin's different FTP is skipped, the entry stays as it is
    crate::thresholds::save_entry(&g.db, &g.rides, crate::thresholds::EntryInput::new(Metric::Ftp, 270.0, today, ThresholdSource::Manual), NOW, TZ).unwrap();
    g.src.thresholds = GarminThresholds { ftp_w: Some(290.0), ..Default::default() };
    let r = g.sync(NOW + 1);
    assert!(r.thresholds.is_empty() && r.errors.is_empty(), "{:?}", r.errors);
    let e = entries(&g.db).into_iter().find(|e| e.metric == Metric::Ftp && e.from == today).unwrap();
    assert_eq!((e.value, e.source), (270.0, ThresholdSource::Manual));

    // HR: a resting HR of 60 and LTHR 170 are stored; a Garmin max HR of 150 (below LTHR) and an LTHR of 200 (above max 190) are skipped
    let rider = storage::rider_settings(&g.db.conn()).unwrap().unwrap();
    storage::put(&g.db.conn(), &storage::RiderSettings { updated_at: rider.updated_at + 1, max_hr: Some(190), resting_hr: Some(60), lthr_bpm: Some(170), ..rider }).unwrap();
    g.src.thresholds = GarminThresholds { max_hr: Some(150), ..Default::default() };
    assert!(g.sync(NOW + 2).thresholds.is_empty(), "max HR below LTHR");
    g.src.thresholds = GarminThresholds { lthr_bpm: Some(200), ..Default::default() };
    assert!(g.sync(NOW + 3).thresholds.is_empty(), "LTHR above max HR");
    g.src.thresholds = GarminThresholds { max_hr: Some(195), ..Default::default() };
    assert_eq!(g.sync(NOW + 4).thresholds, ["Max HR 195 bpm from Garmin"]);
}

#[test]
fn state_file_and_shapes() {
    let db = test_db();
    assert!(state_or_init(&db, NOW).is_none(), "not connected");
    let s = GarminState::new(NOW);
    assert_eq!(s.pull_from, NOW - 90 * DAY_MS);
    let v = serde_json::to_value(&s).unwrap();
    for k in ["connectedAt", "pullFrom", "newestPulled", "lastSyncAt", "lastResult", "authExpired", "lastWeightAt", "readiness", "pushCalendar"] {
        assert!(v.get(k).is_some(), "{k}");
    }
    let old: GarminState = serde_json::from_value(json!({ "connectedAt": 5, "pullFrom": 1 })).unwrap();
    assert!(old.push_calendar && !old.auth_expired);
    // files written before uploading was removed still load, the old fields are ignored
    let old: GarminState = serde_json::from_value(json!({
        "connectedAt": 5, "pullFrom": 1, "autoUpload": false, "pushCalendar": false,
        "uploadErrors": { "a": { "message": "m", "updatedAt": 1 } },
        "lastResult": { "at": 1, "imported": 2, "linked": 0, "rpeSet": 0, "uploaded": 3, "weightKg": null, "calendar": { "created": 0, "updated": 0, "removed": 0 }, "errors": [] },
    }))
    .unwrap();
    assert!(!old.push_calendar);
    assert_eq!(old.last_result.map(|r| r.imported), Some(2));

    // first connection creates the state, a reconnection keeps it and clears authExpired
    connected(&db, NOW).unwrap();
    let mut st = load_state(&db).unwrap();
    st.auth_expired = true;
    st.push_calendar = false;
    save_state(&db, &st).unwrap();
    connected(&db, NOW + DAY_MS).unwrap();
    let st = load_state(&db).unwrap();
    assert_eq!((st.connected_at, st.auth_expired, st.push_calendar), (NOW, false, false));

    let r = SyncReport { at: 1, weight_kg: Some(66.0), errors: vec!["x".into()], ..Default::default() };
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({ "at": 1, "imported": 0, "linked": 0, "rpeSet": 0, "bikesSet": 0, "weightKg": 66.0, "thresholds": [],
                "calendar": { "created": 0, "updated": 0, "removed": 0, "orphans": 0 }, "errors": ["x"] })
    );
    let status = status(&db, &GarminSync::default());
    assert_eq!(
        serde_json::to_value(&status).unwrap(),
        json!({ "connected": false, "displayName": null, "authExpired": false, "connectedAt": null, "lastSyncAt": null,
                "lastResult": null, "pushCalendar": true, "history": null, "historyRunning": false, "syncing": false, "otherDevice": null })
    );
    let l = GarminLink { id: "s".into(), updated_at: 2, deleted: false, workout_id: 3, schedule_id: None, date: "2026-11-23".into(), hash: "h".into() };
    assert_eq!(
        serde_json::to_value(&l).unwrap(),
        json!({ "id": "s", "updatedAt": 2, "deleted": false, "workoutId": 3, "scheduleId": null, "date": "2026-11-23", "hash": "h" })
    );
}

#[test]
fn run_state_keeps_options_changed_meanwhile() {
    let mut disk = GarminState::new(NOW);
    disk.push_calendar = false;
    let mut run = GarminState::new(NOW);
    run.last_sync_at = Some(NOW);
    run.newest_pulled = Some(NOW - 1);
    disk.absorb_run(run);
    assert_eq!((disk.push_calendar, disk.last_sync_at, disk.newest_pulled), (false, Some(NOW), Some(NOW - 1)));
}

#[test]
fn every_session_goes_as_its_garmin_form() {
    use velo_core::workout::RampRole;
    let db = test_db();
    let w = Workout {
        name: "SST".into(),
        blocks: vec![
            Block::ramp(RampRole::Warmup, 600, 0.45, 0.70).with_cadence(90),
            Block::steady(300, 0.65),
            Block::intervals(2, 600, 0.90, 300, 0.55),
            Block::ramp(RampRole::Cooldown, 600, 0.60, 0.40),
        ],
        ..Default::default()
    };
    let mut s = session("o", 2, endurance());
    s.workout = Some(w.clone());
    let body = session_body(&db.conn(), &s, 250.0);
    let st = |v: &serde_json::Value| v["workoutSegments"][0]["workoutSteps"].as_array().unwrap().clone();
    let o = st(&body);
    assert_eq!(o.len(), 3, "open warm-up, the set, open cool-down");
    assert_eq!((o[0]["endConditionValue"].clone(), o[0]["targetType"]["workoutTargetTypeKey"].clone()), (json!(900), json!("no.target")));
    let kids = o[1]["workoutSteps"].as_array().unwrap();
    assert_eq!((kids[0]["targetValueOne"].clone(), kids[0]["targetValueTwo"].clone()), (json!(213), json!(238)), "±5 % FTP");
    assert_eq!((o[2]["endConditionValue"].clone(), o[2]["targetType"]["workoutTargetTypeKey"].clone()), (json!(600), json!("no.target")));
    // A neutral (generated) workout goes as it is stored.
    let neutral = velo_core::workout::garmin_form(&w);
    s.workout = Some(neutral);
    assert_eq!(session_body(&db.conn(), &s, 250.0), body);
    // An event: one open step.
    let ev = session("l", 2, SessionKind::Event);
    assert_eq!(st(&session_body(&db.conn(), &ev, 250.0)).len(), 1);
}

// ---- full history import ----

/// `n` old Garmin rides, one every 9 days going back from 100 days ago, newest first,
/// plus one recent ride the regular pull owns.
fn history_setup(n: i64) -> World {
    let mut g = World::new(); // pull_from = 90 days ago
    let recent = remote(9_999, "road_biking", NOW - 5 * DAY_MS);
    g.src.fits.insert(recent.id, fit(Sport::Cycling, recent.start_ms));
    g.src.activities.push(recent);
    for i in 0..n {
        let r = remote(1_000 + i, "road_biking", NOW - (100 + 9 * i) * DAY_MS);
        g.src.fits.insert(r.id, fit(Sport::Cycling, r.start_ms));
        g.src.activities.push(r);
    }
    g
}

fn activities(db: &Db) -> Vec<Activity> {
    storage::list::<Activity>(&db.conn()).unwrap()
}

fn fit_calls(src: &FakeSource) -> Vec<i64> {
    src.calls.iter().filter_map(|c| c.strip_prefix("fit ")).map(|id| id.parse().unwrap()).collect()
}

#[test]
fn history_imports_older_than_pull_from() {
    let mut g = history_setup(120);
    g.history().unwrap();
    let acts = activities(&g.db);
    assert_eq!(acts.len(), 120);
    assert!(acts.iter().all(|a| a.source == Source::Garmin && a.start_time < g.st.pull_from));
    assert_eq!(fit_calls(&g.src), (1_000..1_120).rev().collect::<Vec<_>>(), "oldest first, the recent one left alone");
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.started_at, h.finished_at, h.imported, h.skipped), (NOW, Some(NOW), 120, 0));
    assert_eq!(g.st.newest_pulled, None, "the regular pull's window is untouched");
    let last = g.progress.take().unwrap();
    assert_eq!((last.listed, last.done, last.total), (121, 120, 120));

    // again: nothing new
    g.src.calls.clear();
    g.history().unwrap();
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.imported, h.finished_at.is_some()), (0, true));
    assert_eq!(activities(&g.db).len(), 120);
    assert_eq!(fit_calls(&g.src), Vec::<i64>::new());
}

#[test]
fn history_stops_on_rate_limit_and_resumes() {
    let mut g = history_setup(20);
    // oldest first: 1019, 1018, … the 10th download is 1010
    g.src.fit_errors.insert(1_010, http(429));
    let r = g.history();
    let Err(Stop::Other(m)) = r else { panic!("{r:?}") };
    assert_eq!(m, "Garmin is limiting requests. Press Import again later to continue.");
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.imported, h.finished_at), (9, None));
    assert_eq!(activities(&g.db).len(), 9);

    g.src.fit_errors.clear();
    g.src.calls.clear();
    g.history().unwrap();
    assert_eq!(fit_calls(&g.src).len(), 11, "only what is missing");
    assert_eq!(activities(&g.db).len(), 20);
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.imported, h.finished_at), (20, Some(NOW)), "a resumed import counts both parts");
}

#[test]
fn history_stops_at_an_error_the_next_download_would_meet_too() {
    type Expected = fn(&Stop) -> bool;
    let offline: Expected = |s| matches!(s, Stop::Other(m) if m.contains("offline"));
    let signed_out: Expected = |s| matches!(s, Stop::Auth(_));
    let outage: Expected = |s| matches!(s, Stop::Other(_));
    // the errors by ride, why the import stops, and the downloads up to there (oldest ride first)
    for (errors, expected, downloads) in [
        (vec![(1_002, Error::Net("offline".into()))], offline, vec![1_004, 1_003, 1_002]),
        (vec![(1_002, Error::Auth("sign in again".into()))], signed_out, vec![1_004, 1_003, 1_002]),
        // one server error is that ride's problem, two in a row are an outage
        (vec![(1_003, http(503)), (1_002, http(503))], outage, vec![1_004, 1_003, 1_002]),
        // Garmin refuses everything
        ((1_000..1_005).map(|id| (id, http(403))).collect(), outage, vec![1_004, 1_003]),
    ] {
        let mut g = history_setup(5);
        g.src.fit_errors.extend(errors);
        let stop = g.history().unwrap_err();
        assert!(expected(&stop), "{stop:?}");
        assert_eq!(fit_calls(&g.src), downloads, "{stop:?}");
        let h = g.st.history.clone().unwrap();
        assert_eq!((h.imported as usize, h.finished_at), (activities(&g.db).len(), None), "{stop:?}");
    }
}

#[test]
fn history_one_broken_activity_does_not_block_the_rest() {
    let mut g = history_setup(6);
    g.src.fits.remove(&1_005); // 404
    g.src.fits.insert(1_004, b"junk".to_vec());
    g.src.fit_errors.insert(1_002, http(500));
    g.history().unwrap();
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.imported, h.skipped, h.failed, h.finished_at), (3, 0, 3, Some(NOW)));
}

/// Rides uploaded to Garmin as TCX or GPX have no FIT file: however many, the import goes on.
#[test]
fn history_skips_rides_without_a_fit_file() {
    let mut g = history_setup(6);
    for id in [1_005, 1_004, 1_003] {
        g.src.fit_errors.insert(id, Error::NoFit("no FIT file in Garmin's zip".into()));
    }
    g.history().unwrap();
    let h = g.st.history.clone().unwrap();
    assert_eq!((h.imported, h.failed, h.finished_at), (3, 3, Some(NOW)));
}

#[test]
fn history_stops_when_a_file_cannot_be_stored() {
    let mut g = history_setup(3);
    std::fs::write(g.db.dir().join("activities"), b"in the way").unwrap();
    assert!(matches!(g.history(), Err(Stop::Other(m)) if m.contains("store")));
    assert_eq!(g.st.history.clone().unwrap().finished_at, None);
}

/// The app can be killed at any time: what came in so far is on disk before each download.
#[test]
fn history_state_is_saved_as_it_goes() {
    let mut g = history_setup(3);
    save(&g.db, &Session::default()).unwrap();
    save_state(&g.db, &g.st).unwrap();
    let seen = std::cell::RefCell::new(vec![]);
    let stop = |db: &Db| {
        let h = load_state(db).unwrap().history.unwrap();
        seen.borrow_mut().push((h.imported, h.finished_at));
        None
    };
    g.history_until(stop).unwrap();
    assert_eq!(seen.into_inner(), [(0, None), (1, None), (2, None)]);
}

#[test]
fn history_stops_when_a_ride_starts() {
    let mut g = history_setup(5);
    let r = g.history_until(|db| (activities(db).len() >= 2).then(|| "A ride started".into()));
    assert!(matches!(&r, Err(Stop::Other(m)) if m == "A ride started"), "{r:?}");
    assert_eq!(fit_calls(&g.src).len(), 2, "stopped before the next download");
    assert_eq!(g.st.history.clone().unwrap().finished_at, None);
}

#[test]
fn history_links_a_local_ride() {
    let mut g = history_setup(3);
    store_with_fit(&g.db, &activity("mine", Sport::IndoorCycling, Source::FitImport, NOW - 109 * DAY_MS + 60_000));
    g.history().unwrap();
    assert_eq!(stored(&g.db, "mine").garmin_id, Some(1_001), "the local ride wins");
    assert_eq!(activities(&g.db).len(), 3);
}

/// A ride older than every dated FTP is analysed with the earliest one known (D-50).
#[test]
fn history_ftp_for_old_rides() {
    let mut g = history_setup(1);
    for (id, days, value) in [("early", 50, 230.0), ("late", 10, 260.0)] {
        storage::put(&g.db.conn(), &ftp_entry(id, value, today().shift(-days))).unwrap();
    }
    g.history().unwrap();
    assert_eq!(activities(&g.db)[0].ftp_w, Some(230.0));
}

#[test]
fn history_is_kept_in_the_state_file() {
    let mut g = setup();
    save(&g.db, &Session::default()).unwrap();
    save_state(&g.db, &g.st).unwrap();
    g.st.history = Some(HistoryState { started_at: 1, finished_at: Some(2), imported: 3, skipped: 4, failed: 5, thresholds: 6 });
    store_run(&g.db, g.st.clone());
    assert_eq!(load_state(&g.db).unwrap().history, g.st.history);
    // and a regular run leaves it alone
    g.st = load_state(&g.db).unwrap();
    g.sync(NOW);
    store_run(&g.db, g.st);
    assert!(load_state(&g.db).unwrap().history.is_some());
}

// ---------------------------------------------------------------------------
// Garmin gear (D-60)

fn put_bike(db: &Db, name: &str) {
    storage::put(&db.conn(), &testutil::bike(name)).unwrap();
}

fn put_ride(db: &Db, id: &str, sport: Sport, garmin_id: Option<i64>, bike: Option<&str>) {
    let mut a = activity(id, sport, Source::Garmin, NOW - DAY_MS);
    a.garmin_id = garmin_id;
    a.bike_id = bike.map(str::to_string);
    storage::put(&db.conn(), &a).unwrap();
}

fn bike_of(db: &Db, id: &str) -> Option<String> {
    stored(db, id).bike_id
}

/// Two bikes "road" and "gravel", matched to Garmin's "r" and "g".
fn gear_setup() -> World {
    let g = World::new();
    for (bike, uuid) in [("road", "r"), ("gravel", "g")] {
        put_bike(&g.db, bike);
        set_gear(&g.db, uuid, Some(bike), NOW).unwrap();
    }
    g
}

#[test]
fn gear_sets_the_bike_of_every_ride() {
    let mut g = gear_setup();
    put_ride(&g.db, "a", Sport::Cycling, Some(1), None);
    put_ride(&g.db, "b", Sport::IndoorCycling, Some(2), Some("gravel")); // the default bike
    put_ride(&g.db, "c", Sport::Cycling, Some(3), None);
    put_ride(&g.db, "run", Sport::Running, Some(4), None);
    put_ride(&g.db, "local", Sport::Cycling, None, Some("gravel"));
    g.src.gear.insert("r".into(), vec![4, 2, 1, 77]);
    g.src.gear.insert("g".into(), vec![]);
    let (r, report) = g.gear();
    r.unwrap();
    assert_eq!(report.bikes_set, 2);
    assert_eq!(bike_of(&g.db, "a").as_deref(), Some("road"));
    assert_eq!(bike_of(&g.db, "b").as_deref(), Some("road"));
    assert_eq!(bike_of(&g.db, "c"), None, "no gear on Garmin: left alone");
    assert_eq!(bike_of(&g.db, "run"), None);
    assert_eq!(bike_of(&g.db, "local").as_deref(), Some("gravel"));
    let before = stored(&g.db, "a").updated_at;
    assert_eq!(g.gear().1.bikes_set, 0);
    assert_eq!(stored(&g.db, "a").updated_at, before, "nothing rewritten when nothing changed");
}

#[test]
fn gear_leaves_the_riders_own_choice() {
    let mut g = gear_setup();
    put_ride(&g.db, "a", Sport::Cycling, Some(1), None);
    g.src.gear.insert("r".into(), vec![1]);
    g.src.gear.insert("g".into(), vec![]);
    g.gear().0.unwrap();
    // changed in BikeTo: stays
    crate::wear::set_bike(&mut g.db.conn(), &["a".into()], None, NOW + 9).unwrap();
    g.st.gear_applied = None;
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "a"), None);
    // changed on Garmin: follows
    g.src.gear.insert("r".into(), vec![]);
    g.src.gear.insert("g".into(), vec![1]);
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "a").as_deref(), Some("gravel"));
}

/// All rides when the matching changed, else only the newest page.
#[test]
fn gear_goes_through_all_rides_only_when_needed() {
    let mut g = gear_setup();
    put_ride(&g.db, "old", Sport::Cycling, Some(1), None);
    g.src.gear.insert("r".into(), (1..=250).rev().collect());
    g.src.gear.insert("g".into(), vec![]);
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "old").as_deref(), Some("road"));
    g.src.calls.clear();
    g.gear().0.unwrap();
    assert_eq!(g.src.calls, ["gear_activities g 0", "gear_activities r 0"]);
    // matched to another bike: every ride again
    set_gear(&g.db, "r", Some("gravel"), NOW + 1).unwrap();
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "old").as_deref(), Some("gravel"));
}

#[test]
fn gear_failure_is_tried_again_in_full() {
    let mut g = gear_setup();
    put_ride(&g.db, "a", Sport::Cycling, Some(1), None);
    g.src.gear.insert("g".into(), vec![]);
    g.src.gear.insert("r".into(), vec![1]);
    g.src.fail.insert("gear_activities", Error::Net("down".into()));
    let (r, report) = g.gear();
    r.unwrap();
    assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
    assert!(report.errors[0].starts_with("Bikes: gravel: "), "{:?}", report.errors);
    assert_eq!(g.st.gear_applied, None);
    // an expired sign-in stops the run
    g.src.fail.insert("gear_activities", Error::Auth("expired".into()));
    assert!(matches!(g.gear().0, Err(Stop::Auth(_))));
    g.src.fail.clear();
    // one bike deleted from Garmin doesn't stop the other
    g.src.gear.remove("g");
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "a").as_deref(), Some("road"));
}

/// No ride at all on any matched bike is more likely a problem than the truth.
#[test]
fn gear_that_is_all_empty_is_not_taken_for_done() {
    let mut g = gear_setup();
    g.src.gear.insert("r".into(), vec![]);
    g.src.gear.insert("g".into(), vec![]);
    g.gear().0.unwrap();
    assert_eq!(g.st.gear_applied, None);
}

/// A ride with two matched bikes on Garmin keeps the one it got, whatever order they come in.
#[test]
fn gear_with_two_bikes_on_a_ride_does_not_flip() {
    let mut g = gear_setup();
    put_ride(&g.db, "a", Sport::Cycling, Some(1), None);
    g.src.gear.insert("g".into(), (1..=250).rev().collect()); // "a" is past the newest page
    g.src.gear.insert("r".into(), vec![1]);
    g.gear().0.unwrap();
    let first = bike_of(&g.db, "a");
    assert_eq!(first.as_deref(), Some("gravel"));
    g.gear().0.unwrap();
    assert_eq!(bike_of(&g.db, "a"), first);
}

/// A matched Garmin bike that Garmin no longer lists can still be unmatched.
#[test]
fn gear_rows_keep_a_match_garmin_no_longer_lists() {
    let map: GearMap = [("gone".to_string(), "road".to_string()), ("u".to_string(), "gravel".to_string())].into();
    let rows = gear_rows(vec![RemoteGear { uuid: "u".into(), name: "G".into(), retired: false }], &map);
    let got: Vec<_> = rows.iter().map(|r| (r.gear.uuid.as_str(), r.bike_id.as_deref(), r.gear.retired)).collect();
    assert_eq!(got, [("u", Some("gravel"), false), ("gone", Some("road"), true)]);
}

#[test]
fn gear_without_a_match_asks_garmin_nothing() {
    let mut g = World::new();
    put_bike(&g.db, "road");
    g.gear().0.unwrap();
    assert!(g.src.calls.is_empty());
}

/// The sync sets a new ride's bike in the same run, and the history import does all rides.
#[test]
fn gear_runs_with_the_sync_and_after_a_history_import() {
    let mut g = setup();
    put_bike(&g.db, "road");
    set_gear(&g.db, "r", Some("road"), NOW).unwrap();
    g.src.gear.insert("r".into(), vec![501]);
    let r = g.sync(NOW);
    assert_eq!((r.errors.clone(), r.bikes_set), (vec![], 1));
    let pulled = activities(&g.db).into_iter().find(|a| a.garmin_id == Some(501)).unwrap();
    assert_eq!(pulled.bike_id.as_deref(), Some("road"));
    assert!(g.st.gear_applied.is_some());

    let mut g = history_setup(3);
    put_bike(&g.db, "road");
    set_gear(&g.db, "r", Some("road"), NOW).unwrap();
    g.st.gear_applied = Some([("r".to_string(), "road".to_string())].into());
    g.src.gear.insert("r".into(), (2_000..2_200).chain([1_000, 1_002]).collect());
    g.history().unwrap();
    assert_eq!(activities(&g.db).iter().filter(|a| a.bike_id.as_deref() == Some("road")).count(), 2);
}

/// An import that stopped early leaves the next sync to go through every ride.
#[test]
fn gear_is_due_after_a_stopped_history_import() {
    let mut g = history_setup(3);
    g.st.gear_applied = Some(Default::default());
    assert!(g.history_until(|_| Some("a ride".into())).is_err());
    assert_eq!(g.st.gear_applied, None);
    save(&g.db, &Session::default()).unwrap();
    save_state(&g.db, &GarminState { gear_applied: Some(Default::default()), ..g.st.clone() }).unwrap();
    store_run(&g.db, g.st);
    assert_eq!(load_state(&g.db).unwrap().gear_applied, None, "kept in the state file");
}

#[test]
fn a_garmin_bike_matches_one_bike() {
    let g = World::new();
    put_bike(&g.db, "road");
    put_bike(&g.db, "gravel");
    set_gear(&g.db, "u", Some("road"), NOW).unwrap();
    set_gear(&g.db, "v", Some("road"), NOW).unwrap();
    set_gear(&g.db, "u", Some("gravel"), NOW + 1).unwrap();
    let pairs = |l: &[(&str, &str)]| l.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(gear_map(&g.db).unwrap(), pairs(&[("u", "gravel"), ("v", "road")]));
    set_gear(&g.db, "u", None, NOW + 2).unwrap();
    assert_eq!(gear_map(&g.db).unwrap(), pairs(&[("v", "road")]));
    assert!(set_gear(&g.db, "u", Some("nope"), NOW).is_err());
    crate::wear::delete_bike(&mut g.db.conn(), "road", NOW + 3).unwrap();
    assert!(gear_map(&g.db).unwrap().is_empty());
}

// ---- strength (D-63) ----

fn legs(id: &str, offset: i32, level: u16) -> PlannedSession {
    use velo_core::strength::{StrengthSession, build};
    let exercises = build(StrengthSession::Legs, 0, 3, &Default::default(), &|_| level);
    PlannedSession {
        title: "Legs".into(),
        role: Role::Strength,
        target_tss: 0.0,
        duration_min: 40,
        ..session(id, offset, SessionKind::Strength { session: StrengthSession::Legs, exercises })
    }
}

fn put(g: &World, s: PlannedSession, at: i64) {
    storage::put(&g.db.conn(), &PlannedSession { updated_at: at, ..s }).unwrap();
}

#[test]
fn strength_is_pushed_and_follows_the_plan() {
    let mut g = World::new();
    put(&g, legs("l", 2, 0), 1);
    let r = g.sync(NOW);
    assert_eq!((r.errors, r.calendar.created), (vec![], 1));
    let link = links(&g.db).remove(0);
    let body = g.src.workouts[&link.workout_id].clone();
    assert_eq!((body["workoutName"].as_str(), body["sportType"]["sportTypeKey"].as_str()), (Some("Legs"), Some("strength_training")));
    let text = body["description"].as_str().unwrap();
    assert!(text.starts_with("BikeTo · Strength. ") && text.contains(BIKETO_MARK) && !text.contains("TSS"), "{text}");
    assert_eq!(g.src.schedules[&link.schedule_id.unwrap()].1, today().shift(2).to_string());

    // Moved: the same workout on its new day.
    put(&g, legs("l", 4, 0), 2);
    g.src.calls.clear();
    assert_eq!(g.sync(NOW + HOUR).calendar.updated, 1);
    assert_eq!((g.calls("create_workout"), g.calls("update_workout"), g.calls("schedule")), (0, 0, 1));
    let moved = links(&g.db).remove(0);
    assert_eq!((moved.workout_id, moved.date), (link.workout_id, today().shift(4).to_string()));

    // Harder after progress: the same workout, updated in place.
    put(&g, legs("l", 4, 1), 3);
    g.src.calls.clear();
    assert_eq!(g.sync(NOW + 2 * HOUR).calendar.updated, 1);
    assert_eq!((g.calls("create_workout"), g.calls("update_workout"), g.calls("schedule")), (0, 1, 0));
    assert_ne!(g.src.workouts[&link.workout_id], body);

    // Nothing new: nothing sent. Skipped: gone.
    g.src.calls.clear();
    g.sync(NOW + 3 * HOUR);
    assert_eq!(g.calls("update_workout") + g.calls("schedule") + g.calls("create_workout"), 0);
    put(&g, PlannedSession { skipped: true, ..legs("l", 4, 1) }, 4);
    assert_eq!(g.sync(NOW + 4 * HOUR).calendar.removed, 1);
    assert!(g.src.workouts.is_empty());
}

#[test]
fn a_strength_recording_marks_its_session_done() {
    let mut g = World::new();
    g.st = GarminState::new(NOW - 10 * DAY_MS);
    put(&g, legs("l", -1, 0), 1);
    let start = NOW - DAY_MS;
    let mut a = activity("x", Sport::Strength, Source::App, start);
    a.workout_name = Some("Legs".into());
    a.name = "Legs".into();
    g.src.fits.insert(700, testutil::fit(&a));
    g.src.activities = vec![RemoteActivity { duration_s: 2400, name: "Legs".into(), ..remote(700, "strength_training", start) }];
    let r = g.sync(NOW);
    assert_eq!((r.errors, r.imported), (vec![], 1));
    let conn = g.db.conn();
    let s = crate::plan::get_session(&conn, "l").unwrap();
    let acts = storage::list::<Activity>(&conn).unwrap();
    assert_eq!(acts[0].sport, Sport::Strength);
    let states = velo_core::plan::session_states(&[s], &acts, &Default::default(), TZ, today());
    assert_eq!((states[0].status, states[0].activity_id.as_deref()), (SessionStatus::Done, Some(acts[0].id.as_str())), "{:?}", acts[0]);
}

/// A BikeTo ride without a strap, and the watch's file of it.
fn strapless(watch: impl FnOnce(&Activity) -> Option<Vec<u8>>) -> World {
    let mut g = World::new();
    let bare: Vec<_> = testutil::samples(120).into_iter().map(|s| velo_core::ride::Sample { hr_bpm: None, ..s }).collect();
    let a = Activity::from_samples(testutil::new_activity("ride", Sport::IndoorCycling, Source::App, NOW - DAY_MS), &bare).unwrap();
    storage::put(&g.db.conn(), &a).unwrap();
    storage::write_atomic(&storage::fit_path(g.db.dir(), "ride"), &velo_core::fit::encode_activity(&a, &bare, a.start_time)).unwrap();
    g.src.activities = vec![remote(700, "indoor_cycling", a.start_time)];
    g.src.fits.extend(watch(&a).map(|f| (700, f)));
    g
}

#[test]
fn a_ride_without_a_strap_takes_the_watch_heart_rate() {
    let mut g = strapless(|a| Some(testutil::fit(a)));
    assert_eq!(stored(&g.db, "ride").avg_hr_bpm, None);
    let r = g.sync(NOW);
    assert_eq!((r.errors, r.linked), (vec![], 1));
    let a = stored(&g.db, "ride");
    assert_eq!((a.avg_hr_bpm, a.max_hr_bpm, a.watch_hr, a.avg_power_w), (Some(140.0), Some(140), Some(true), Some(200.0)));
    let view = analytics::activity_analysis_for(&g.db, "ride").unwrap();
    assert!(view.hr.iter().all(|h| *h == Some(140)), "the chart has it");
    assert!(storage::fit_changed(g.db.dir(), "ride"), "WebDAV gets the new file");
    g.sync(NOW + HOUR);
    assert_eq!((g.calls("fit"), stored(&g.db, "ride").updated_at), (1, a.updated_at), "asked once");
}

#[test]
fn a_watch_without_heart_rate_is_asked_once_and_a_failure_again() {
    let mut g = strapless(|a| {
        let bare: Vec<_> = testutil::samples(120).into_iter().map(|s| velo_core::ride::Sample { hr_bpm: None, ..s }).collect();
        Some(velo_core::fit::encode_activity(a, &bare, a.start_time))
    });
    g.src.fit_errors.insert(700, http(500));
    assert_eq!(g.sync(NOW).errors.len(), 1);
    assert_eq!(stored(&g.db, "ride").watch_hr, None);
    g.src.fit_errors.clear();
    assert!(g.sync(NOW + HOUR).errors.is_empty());
    let a = stored(&g.db, "ride");
    assert_eq!((a.avg_hr_bpm, a.watch_hr), (None, Some(false)));
    g.sync(NOW + 2 * HOUR);
    assert_eq!(g.calls("fit"), 2);
}
