use std::collections::BTreeMap;

use super::*;
use crate::activity::{Activity, Sport};
use crate::analytics::dashboard::FormNow;
use crate::analytics::load::{DayLoad, Fitness, FormBand, fitness_series, form_pct};
use crate::analytics::testutil::act;
use crate::generator::{RiderProfile, WorkoutKind as K};
use crate::workout::{Block, Workout};
use crate::profile::{Experience, Goal, TrainingProfile, WeakSpot};

fn d(s: &str) -> Day {
    Day::parse(s).unwrap()
}

const MON: &str = "2026-11-23";

fn slot(min: u32) -> DaySlot {
    DaySlot {
        ride: min > 0,
        minutes: min,
    }
}

/// Tue 60, Thu 75, Sat 90, Sun 180 (long).
fn grid4() -> [DaySlot; 7] {
    [
        slot(0),
        slot(60),
        slot(0),
        slot(75),
        slot(0),
        slot(90),
        slot(180),
    ]
}

fn req(length: PlanLength, grid: [DaySlot; 7]) -> PlanRequest {
    PlanRequest {
        start: d(MON),
        length,
        goal: Goal::RaiseFtp,
        style: PlanStyle::SweetSpot,
        ftp_tests: false,
        grid,
        seed: 42,
        current_hours: None,
        rest_days: None,
        events: Vec::new(),
    }
}

fn input(request: PlanRequest) -> GenInput {
    GenInput {
        request,
        profile: TrainingProfile {
            weekly_hours: 7.0,
            ..Default::default()
        },
        rider: RiderProfile::default(),
        current: CurrentLoad {
            ctl: 50.0,
            atl: 50.0,
            weekly_tss: Some(330.0),
            weekly_hours: Some(6.5),
            best_weekly_tss: None,
        },
        with_workouts: false,
        recent_zones: None,
    }
}

fn weeks(n: u32) -> PlanLength {
    PlanLength::Weeks { weeks: n }
}

fn phases_of(p: &PlanDraft) -> Vec<Phase> {
    p.weeks.iter().map(|w| w.phase).collect()
}

/// Draft → stored plan and sessions with ids `s0, s1, …`.
fn store(draft: &PlanDraft, request: PlanRequest) -> (Plan, Vec<PlannedSession>) {
    let plan = Plan {
        id: "p".into(),
        updated_at: 1,
        deleted: false,
        created_at: 1,
        name: draft.name.clone(),
        request,
        weeks: draft.weeks.clone(),
        grid_changes: Vec::new(),
        anchor: None,
    };
    let sessions = draft
        .sessions
        .iter()
        .enumerate()
        .map(|(i, s)| PlannedSession {
            id: format!("s{i}"),
            plan_id: Some("p".into()),
            updated_at: 1,
            ..s.clone()
        })
        .collect();
    (plan, sessions)
}

fn no_adjacent_hard(sessions: &[PlannedSession]) {
    let mut hard: Vec<Day> = sessions
        .iter()
        .filter(|s| !s.deleted && !s.skipped && s.is_hard())
        .map(|s| s.date)
        .collect();
    hard.sort();
    for w in hard.windows(2) {
        assert!(
            w[1].since(w[0]) > 1,
            "hard days {} and {} are adjacent",
            w[0],
            w[1]
        );
    }
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

#[test]
fn eight_weeks_phases_and_ramp() {
    let mut i = input(req(weeks(8), grid4()));
    i.current.weekly_tss = Some(220.0);
    let p = generate(&i).unwrap();
    use Phase::*;
    assert_eq!(
        phases_of(&p),
        vec![Base, Base, Build, Recovery, Build, Build, Peak, Recovery]
    );
    assert_eq!(p.name, "Raise FTP · 8 weeks");
    assert_eq!(p.weeks[0].start, d(MON));
    assert!(
        p.weeks
            .iter()
            .enumerate()
            .all(|(i, w)| w.index == i as u32 + 1)
    );
    // Loading weeks grow by ≤ 10 %, recovery weeks are much lighter.
    let t: Vec<f64> = p.weeks.iter().map(|w| w.target_tss).collect();
    assert!(t[1] > t[0] && t[1] <= t[0] * 1.12, "{t:?}");
    assert!(t[3] < 0.7 * t[2], "{t:?}");
    assert!(t[4] > t[3]);
    // Week target = Σ sessions; time = Σ durations.
    for w in &p.weeks {
        let ss: Vec<_> = p
            .sessions
            .iter()
            .filter(|s| s.date.week_start() == w.start)
            .collect();
        let sum: f64 = ss.iter().map(|s| s.target_tss).sum();
        assert!(
            (sum - w.target_tss).abs() < 0.5,
            "{} vs {}",
            sum,
            w.target_tss
        );
        assert_eq!(ss.iter().map(|s| s.duration_min).sum::<u32>(), w.target_min);
        // A recovery week gives up a ride rather than cut it to half an hour.
        let least = if w.phase == Phase::Recovery { 3 } else { 4 };
        assert!((least..=4).contains(&ss.len()), "{ss:?}");
    }
    // Recovery weeks: shorter, Z2 rides rather than spins.
    let rec: Vec<_> = p
        .sessions
        .iter()
        .filter(|s| s.date.week_start() == p.weeks[3].start)
        .collect();
    // At most one hard session, and short.
    let rec_keys: Vec<_> = rec.iter().filter(|s| s.role == Role::Key).collect();
    assert!(rec_keys.len() <= 1 && rec_keys.iter().all(|s| s.duration_min <= 60));
    assert!(rec.iter().filter(|s| s.role == Role::Easy).count() >= 1, "{rec:?}");
    assert!(rec.iter().filter(|s| s.role == Role::Easy).all(|s| s.kind
        == SessionKind::Workout {
            workout_kind: K::Endurance
        }));
    let sun = rec.iter().find(|s| s.date.weekday() == 6).unwrap();
    assert!((90..=135).contains(&sun.duration_min), "{}", sun.duration_min);
    no_adjacent_hard(&p.sessions);
    // Long day is Sunday, keys Tuesday + Thursday in build weeks.
    let wk3: Vec<_> = p
        .sessions
        .iter()
        .filter(|s| s.date.week_start() == p.weeks[2].start)
        .collect();
    let roles: Vec<(u32, Role)> = wk3.iter().map(|s| (s.date.weekday(), s.role)).collect();
    assert_eq!(
        roles,
        vec![
            (1, Role::Key),
            (3, Role::Key),
            (5, Role::Easy),
            (6, Role::Long)
        ]
    );
    assert_eq!(
        wk3[0].kind,
        SessionKind::Workout {
            workout_kind: K::SweetSpot
        }
    );
    assert_eq!(
        wk3[1].kind,
        SessionKind::Workout {
            workout_kind: K::Threshold
        }
    );
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}

#[test]
fn twelve_week_event_has_taper_and_openers() {
    let mut r = req(
        PlanLength::Event {
            date: d("2027-02-14"),
            name: Some("Gran Fondo".into()),
        },
        grid4(),
    );
    r.style = PlanStyle::Polarized;
    let p = generate(&input(r)).unwrap();
    assert_eq!(p.weeks.len(), 12);
    assert_eq!(p.name, "Gran Fondo");
    assert_eq!(p.weeks[11].phase, Phase::Taper);
    // Blocks of three to five loading weeks, a recovery week after each (D-53).
    assert!(blocks(&phases_of(&p)).iter().all(|n| (3..=5).contains(n)), "{:?}", phases_of(&p));
    assert!(p.weeks.iter().any(|w| w.phase == Phase::Recovery));
    let ev = p
        .sessions
        .iter()
        .find(|s| s.kind == SessionKind::Event)
        .unwrap();
    assert_eq!(ev.date, d("2027-02-14"));
    assert_eq!(ev.title, "Gran Fondo");
    assert_eq!(ev.duration_min, 180);
    let last: Vec<_> = p
        .sessions
        .iter()
        .filter(|s| s.date.week_start() == p.weeks[11].start)
        .collect();
    let op = last
        .iter()
        .find(|s| {
            s.kind
                == SessionKind::Workout {
                    workout_kind: K::Openers,
                }
        })
        .unwrap();
    assert_eq!(op.date, d("2027-02-13"));
    assert!(op.duration_min <= 45);
    // One key, early, before the openers; none after.
    let keys: Vec<_> = last.iter().filter(|s| s.role == Role::Key).collect();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].date.weekday(), 1);
    // A Sunday main race tapers over two weeks (13 days); the race week's load (without the
    // event) is well under the last loading week's.
    assert_eq!(p.weeks[10].phase, Phase::Taper);
    let loading = p.weeks.iter().rev().find(|w| !matches!(w.phase, Phase::Taper | Phase::Recovery)).unwrap();
    let taper: f64 = last
        .iter()
        .filter(|s| s.role != Role::Event)
        .map(|s| s.target_tss)
        .sum();
    assert!(
        taper < 0.65 * loading.target_tss,
        "{taper} vs {}",
        loading.target_tss
    );
    assert!(p.sessions.iter().all(|s| s.date <= d("2027-02-14")));
    no_adjacent_hard(&p.sessions);
}

#[test]
fn event_on_a_rest_day_still_exists() {
    let mut g = grid4();
    g[6] = slot(0);
    let r = req(
        PlanLength::Event {
            date: d("2027-02-14"),
            name: None,
        },
        g,
    );
    let p = generate(&input(r)).unwrap();
    let ev = p.sessions.iter().find(|s| s.role == Role::Event).unwrap();
    assert_eq!((ev.duration_min, ev.title.as_str()), (120, "Event"));
    assert!((ev.target_tss - 144.5).abs() < 0.1);
    assert_eq!(p.name, "Raise FTP · 12 weeks");
}

/// Tue 75, Wed 60, Thu 75, Sat 180, Sun 120: 8 h 30.
fn grid_8h30() -> [DaySlot; 7] {
    [
        slot(0),
        slot(75),
        slot(60),
        slot(75),
        slot(0),
        slot(180),
        slot(120),
    ]
}

/// Week 1 holds at least 85 % of min(current hours, grid time); the loading weeks keep
/// ramping (never down) within the grid.
fn assert_starts_from_current_hours(p: &PlanDraft, hours: f64) {
    let grid_min: u32 = grid_8h30().iter().map(DaySlot::min).sum();
    let want = 0.85 * (hours * 60.0).min(grid_min as f64);
    assert!(
        p.weeks[0].target_min as f64 >= want,
        "week 1: {} min < {want}",
        p.weeks[0].target_min
    );
    let loading: Vec<&PlanWeek> = p
        .weeks
        .iter()
        .filter(|w| matches!(w.phase, Phase::Base | Phase::Build | Phase::Peak))
        .collect();
    for w in loading.windows(2) {
        assert!(w[1].target_tss >= w[0].target_tss - 0.5, "{:?}", p.weeks);
    }
    assert!(loading.last().unwrap().target_tss > loading[0].target_tss + 5.0);
    for w in &p.weeks {
        assert!(w.target_min <= grid_min);
        assert!(w.target_tss <= tss_at(grid_min, 0.80));
    }
}

#[test]
fn current_hours_without_app_data() {
    let mut r = req(weeks(8), grid_8h30());
    r.current_hours = Some(8.0);
    let mut i = input(r);
    i.current = CurrentLoad::default();
    let p = generate(&i).unwrap();
    assert_starts_from_current_hours(&p, 8.0);
    assert!(
        p.weeks[0].target_tss >= 0.95 * 8.0 * 52.0,
        "{:?}",
        p.weeks[0]
    );
}

/// The little-data seed sets the plan's start only: a replan's real fitness below it is
/// taken as it is.
#[test]
fn real_fitness_under_the_seed_is_not_floored() {
    let mut i = input(req(weeks(8), grid_8h30()));
    i.current = CurrentLoad { ctl: 5.0, atl: 5.0, weekly_tss: Some(30.0), weekly_hours: Some(0.5), best_weekly_tss: None };
    i.request.current_hours = Some(8.0);
    let from = i.request.start.shift(9);
    let seeded = super::generate::start_fitness(&i, None, from, 400.0, Some(30.0));
    assert!(seeded.ctl > 40.0, "{seeded:?}");
    let real = Fitness { date: from.shift(-1), load: 0.0, ctl: 8.0, atl: 10.0, tsb: -2.0 };
    let slot = |_: Day| slot(60);
    let live = super::generate::Live {
        from,
        slot: &slot,
        held: &[],
        easy: None,
        easy_key: false,
        stored: &[],
        settled: &[],
        fitness: Some(real),
        weeks: &[],
        anchor: None,
        tired: false,
        fresh: false,
    };
    assert_eq!(super::generate::start_fitness(&i, Some(&live), from, 400.0, Some(30.0)), real);
}

#[test]
fn current_hours_beat_a_little_app_data() {
    // Two 1-hour rides in the last 4 weeks: 30 TSS and 0.5 h a week.
    let little = CurrentLoad {
        ctl: 5.0,
        atl: 5.0,
        weekly_tss: Some(30.0),
        weekly_hours: Some(0.5),
        best_weekly_tss: None,
    };
    let mut r = req(weeks(8), grid_8h30());
    let mut i = input(r.clone());
    i.current = little.clone();
    let without = generate(&i).unwrap();
    r.current_hours = Some(8.0);
    let mut i = input(r);
    i.current = little;
    let p = generate(&i).unwrap();
    assert_starts_from_current_hours(&p, 8.0);
    // Without the stated hours the plan starts from the app's few rides (the old bug).
    assert!(without.weeks[0].target_min < p.weeks[0].target_min / 2);
    // More app data than stated: the data wins.
    let mut r = req(weeks(8), grid_8h30());
    r.current_hours = Some(2.0);
    let mut i = input(r);
    i.current.weekly_tss = Some(400.0);
    let q = generate(&i).unwrap();
    assert!(q.weeks[0].target_tss >= 380.0, "{:?}", q.weeks[0]);
    // The field is optional in JSON.
    let v = serde_json::to_value(req(weeks(8), grid4())).unwrap();
    let mut o = v.as_object().unwrap().clone();
    o.remove("currentHours");
    let back: PlanRequest = serde_json::from_value(serde_json::Value::Object(o)).unwrap();
    assert_eq!(back.current_hours, None);
}

#[test]
fn new_riders_get_two_to_one() {
    let mut i = input(req(weeks(9), grid4()));
    i.profile.experience = Experience::None;
    let p = generate(&i).unwrap();
    use Phase::*;
    let ph = phases_of(&p);
    // Blocks of two to four loading weeks (D-53).
    assert!(blocks(&ph).iter().all(|n| (2..=4).contains(n)), "{ph:?}");
    assert_eq!(ph[8], Recovery);
    assert!(ph.iter().filter(|p| **p == Recovery).count() >= 2, "{ph:?}");
    // Intensity 1 in base for new riders.
    assert!(
        p.sessions
            .iter()
            .filter(|s| s.date < d(MON).shift(7))
            .all(|s| s.intensity == 1)
    );
}

#[test]
fn capacity_caps_load_with_a_warning() {
    let g = [
        slot(0),
        slot(45),
        slot(0),
        slot(0),
        slot(45),
        slot(0),
        slot(0),
    ];
    let mut i = input(req(weeks(6), g));
    i.current.weekly_tss = Some(600.0);
    let p = generate(&i).unwrap();
    assert!(
        p.warnings.iter().any(|w| w.contains("available time")),
        "{:?}",
        p.warnings
    );
    // 45 min key at 0.83 + 45 min long at 0.72 ≈ 90.5 TSS.
    for w in &p.weeks {
        assert!(w.target_tss <= 91.0, "{w:?}");
    }
}

#[test]
fn key_days_never_adjacent_including_sunday_monday() {
    let g = [
        slot(60),
        slot(0),
        slot(60),
        slot(0),
        slot(60),
        slot(0),
        slot(180),
    ];
    let kd = choose_key_days(&g, &[0, 2, 4, 6], 2, &[]);
    assert_eq!(
        kd,
        KeyDays {
            long: Some(6),
            keys: vec![2, 4]
        }
    );
    let mut i = input(req(weeks(10), g));
    i.profile.experience = Experience::ThreePlus;
    let p = generate(&i).unwrap();
    no_adjacent_hard(&p.sessions);
    // Ties → latest long day; earliest keys.
    let flat = [slot(60); 7];
    let kd = choose_key_days(&flat, &[0, 1, 2, 3, 4, 5, 6], 2, &[]);
    assert_eq!(kd.long, Some(6));
    assert_eq!(kd.keys, vec![1, 3]);
    // The earliest best day wins.
    let mut g2 = [
        slot(60),
        slot(0),
        slot(60),
        slot(0),
        slot(60),
        slot(0),
        slot(120),
    ];
    g2[2] = slot(60);
    assert_eq!(choose_key_days(&g2, &[0, 2, 4, 6], 1, &[]).keys, vec![2]);
    let mut g3 = g2;
    g3[4] = slot(90);
    assert_eq!(choose_key_days(&g3, &[0, 2, 4, 6], 1, &[]).keys, vec![4], "more time wins");
    // Fixed hard days count for spacing.
    // (Monday is next to the Sunday long day, Tuesday and Thursday next to the fixed Wednesday.)
    assert_eq!(
        choose_key_days(&flat, &[0, 1, 2, 3, 4, 5, 6], 1, &[2]).keys,
        vec![4]
    );
}

#[test]
fn ftp_tests_placement() {
    let mut r = req(weeks(8), grid4());
    r.ftp_tests = true;
    let p = generate(&input(r)).unwrap();
    let tests: Vec<_> = p
        .sessions
        .iter()
        .filter(|s| s.kind == SessionKind::FtpTest)
        .collect();
    assert_eq!(tests.len(), 2);
    assert_eq!(tests[0].date, d(MON).shift(1)); // week 1, Tuesday
    assert_eq!(tests[1].date, p.weeks[7].start.shift(3)); // last week, Thursday: rested
    assert!(
        tests
            .iter()
            .all(|t| t.role == Role::Test && t.title == "Ramp test" && t.duration_min == 32)
    );
    no_adjacent_hard(&p.sessions);
    // Event plan: the second test ends a recovery week, three weeks or more before.
    let mut r = req(
        PlanLength::Event {
            date: d("2027-02-14"),
            name: None,
        },
        grid4(),
    );
    r.ftp_tests = true;
    let p = generate(&input(r)).unwrap();
    let tests: Vec<_> = p
        .sessions
        .iter()
        .filter(|s| s.kind == SessionKind::FtpTest)
        .collect();
    assert_eq!(tests.len(), 2);
    let w = &p.weeks[(tests[1].date.since(p.weeks[0].start) / 7) as usize];
    assert_eq!(w.phase, Phase::Recovery);
    assert!(d("2027-02-14").since(tests[1].date) >= 21);
}

#[test]
fn start_mid_week_skips_earlier_days() {
    let mut r = req(weeks(4), grid4());
    r.start = d(MON).shift(3); // Thursday
    let p = generate(&input(r)).unwrap();
    assert!(p.sessions.iter().all(|s| s.date >= d(MON).shift(3)));
    assert_eq!(p.weeks[0].start, d(MON));
}

#[test]
fn workouts_and_determinism() {
    let mut i = input(req(weeks(4), grid4()));
    let preview = generate(&i).unwrap();
    assert!(
        preview
            .sessions
            .iter()
            .all(|s| s.workout.is_none() && s.format_id.is_none())
    );
    i.with_workouts = true;
    let a = generate(&i).unwrap();
    let b = generate(&i).unwrap();
    assert_eq!(a, b);
    for s in &a.sessions {
        assert!(s.workout.is_some() && s.format_id.is_some(), "{}", s.title);
        let w = s.workout.as_ref().unwrap();
        assert_eq!(s.title, w.name);
        assert!((crate::workout::estimate_tss(w) - s.target_tss).abs() < 0.1);
    }
    // Same weeks/roles as the preview.
    assert_eq!(
        a.weeks.iter().map(|w| w.phase).collect::<Vec<_>>(),
        phases_of(&preview)
    );
    let mut i2 = i.clone();
    i2.request.seed = 7;
    assert_ne!(generate(&i2).unwrap(), a);
}

#[test]
fn twenty_four_weeks_with_workouts() {
    let g = [
        slot(60),
        slot(75),
        slot(0),
        slot(90),
        slot(60),
        slot(0),
        slot(240),
    ];
    let mut i = input(req(weeks(24), g));
    i.with_workouts = true;
    i.profile.weak_spots = vec![WeakSpot::Sprint];
    let t = std::time::Instant::now();
    let p = generate(&i).unwrap();
    eprintln!("24-week plan with workouts: {:?}", t.elapsed());
    assert_eq!(p.weeks.len(), 24);
    // 6 ride days, 2 rest days a week (D-53): 5 rides, 4 in recovery weeks.
    assert!(p.sessions.len() >= 24 * 4);
    assert!(p.sessions.iter().all(|s| s.workout.is_some()));
}

#[test]
fn goal_adjustments() {
    // Crits: an anaerobic key in peak; Long rides: mixed long day in build.
    let mut i = input(req(weeks(8), grid4()));
    i.request.goal = Goal::Crits;
    let p = generate(&i).unwrap();
    let peak = p
        .weeks
        .iter()
        .find(|w| w.phase == Phase::Peak)
        .unwrap()
        .start;
    assert!(p.sessions.iter().any(|s| s.date.week_start() == peak
        && s.kind
            == SessionKind::Workout {
                workout_kind: K::Anaerobic
            }));
    i.request.goal = Goal::LongRides;
    let p = generate(&i).unwrap();
    let build = p
        .weeks
        .iter()
        .find(|w| w.phase == Phase::Build)
        .unwrap()
        .start;
    let long = p
        .sessions
        .iter()
        .find(|s| s.date.week_start() == build && s.role == Role::Long)
        .unwrap();
    assert_eq!(
        long.kind,
        SessionKind::Workout {
            workout_kind: K::Mixed
        }
    );
    assert_eq!(
        p.sessions
            .iter()
            .filter(|s| s.date.week_start() == build && s.role == Role::Key)
            .count(),
        1
    );
    i.request.goal = Goal::MaintainFitness;
    let p = generate(&i).unwrap();
    assert_eq!(
        p.sessions
            .iter()
            .filter(|s| s.date.week_start() == build && s.role == Role::Key)
            .count(),
        1
    );
}

#[test]
fn errors() {
    let mut r = req(weeks(3), grid4());
    assert_eq!(generate(&input(r.clone())), Err(PlanError::TooShort));
    r.length = weeks(25);
    assert_eq!(generate(&input(r.clone())), Err(PlanError::TooLong));
    r.length = weeks(8);
    r.grid = [slot(0); 7];
    assert_eq!(generate(&input(r.clone())), Err(PlanError::NoRideDays));
    r.grid = grid4();
    r.length = PlanLength::Event {
        date: d(MON).shift(-1),
        name: None,
    };
    assert_eq!(generate(&input(r.clone())), Err(PlanError::EventInPast));
    r.length = PlanLength::Event {
        date: d(MON).shift(10),
        name: None,
    };
    assert_eq!(generate(&input(r.clone())), Err(PlanError::TooShort));
    r.length = PlanLength::Event {
        date: d(MON).shift(7 * 52),
        name: None,
    };
    assert_eq!(generate(&input(r)), Err(PlanError::TooLong));
    assert_eq!(
        serde_json::to_value(PlanError::NoRideDays).unwrap(),
        serde_json::json!("Pick at least one ride day with some time.")
    );
}

#[test]
fn serde_shapes() {
    let k = serde_json::to_value(SessionKind::Workout {
        workout_kind: K::SweetSpot,
    })
    .unwrap();
    assert_eq!(
        k,
        serde_json::json!({"type": "workout", "workoutKind": "sweet_spot"})
    );
    let k = serde_json::to_value(SessionKind::Library {
        workout_id: "w1".into(),
    })
    .unwrap();
    assert_eq!(k, serde_json::json!({"type": "library", "workoutId": "w1"}));
    assert_eq!(
        serde_json::to_value(SessionKind::FtpTest).unwrap(),
        serde_json::json!({"type": "ftpTest"})
    );
    assert_eq!(
        serde_json::to_value(weeks(8)).unwrap(),
        serde_json::json!({"kind": "weeks", "weeks": 8})
    );
    let ev: PlanLength = serde_json::from_str(r#"{"kind":"event","date":"2027-02-14"}"#).unwrap();
    assert_eq!(
        ev,
        PlanLength::Event {
            date: d("2027-02-14"),
            name: None
        }
    );
    assert_eq!(
        serde_json::to_value(PlanStyle::SweetSpot).unwrap(),
        serde_json::json!("sweetSpot")
    );
    let r = req(weeks(8), grid4());
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["ftpTests"], serde_json::json!(false));
    assert_eq!(
        v["grid"][1],
        serde_json::json!({"ride": true, "minutes": 60})
    );
    assert_eq!(serde_json::from_value::<PlanRequest>(v).unwrap(), r);
    let p = generate(&input(r)).unwrap();
    let s = serde_json::to_value(&p.sessions[0]).unwrap();
    for key in [
        "plannedDate",
        "durationMin",
        "targetTss",
        "formatId",
        "activityId",
        "easedFrom",
        "planId",
    ] {
        assert!(s.get(key).is_some(), "{key}");
    }
    assert_eq!(
        serde_json::to_value(&p.weeks[0]).unwrap()["phase"],
        serde_json::json!("base")
    );
}

#[test]
fn ramp_test_shape() {
    let w = ramp_test();
    let steps = w.blocks.len() - 2;
    assert_eq!(steps, 17);
    assert_eq!(w.total_duration_s(), 600 + 17 * 60 + 300);
    assert_eq!(ramp_ftp(400.0), 300.0);
}

#[test]
fn goal_focus_is_distinct_per_goal() {
    for st in [PlanStyle::Polarized, PlanStyle::SweetSpot] {
        let all = goal_focus_all(st);
        assert_eq!(all.len(), Goal::ALL.len());
        for f in &all {
            assert!((f.hard.iter().sum::<f64>() - 1.0).abs() < 1e-9, "{f:?}");
            assert!(f.hard.iter().all(|v| *v >= 0.0));
            assert!(f.easy > 0.4 && f.easy < 0.9);
            assert!((2..=5).contains(&f.dominant));
        }
        // Every pair of goals differs by at least 10 points somewhere in the hard split.
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let diff = (0..4)
                    .map(|z| (a.hard[z] - b.hard[z]).abs())
                    .fold(0.0, f64::max);
                assert!(diff >= 0.05, "{:?} vs {:?}", a.goal, b.goal);
            }
        }
    }
    let p = |g| goal_focus(g, PlanStyle::Polarized);
    assert_eq!(p(Goal::Crits).dominant, 5);
    assert_eq!(p(Goal::LongRides).dominant, 2);
    assert_eq!(p(Goal::TimeTrial).dominant, 3);
    assert_eq!(p(Goal::RaiseFtp).dominant, 3);
    // Sweet spot: more Z3/Z4, less easy riding.
    for g in Goal::ALL {
        let (a, b) = (p(g), goal_focus(g, PlanStyle::SweetSpot));
        assert!(b.hard[0] + b.hard[1] > a.hard[0] + a.hard[1]);
        assert!(b.easy < a.easy);
    }
    let json = serde_json::to_value(p(Goal::Crits)).unwrap();
    assert_eq!(json["goal"], serde_json::json!("crits"));
    assert!(json.get("easy").is_some() && json["hard"].as_array().unwrap().len() == 4);
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

fn session(id: &str, date: Day, kind: SessionKind) -> PlannedSession {
    PlannedSession {
        id: id.into(),
        updated_at: 1,
        deleted: false,
        plan_id: Some("p".into()),
        date,
        planned_date: date,
        role: Role::Easy,
        kind,
        title: id.into(),
        duration_min: 60,
        target_tss: 50.0,
        intensity: 2,
        workout: None,
        format_id: None,
        skipped: false,
        activity_id: None,
        eased_from: None,
        pinned: false, auto_note: None, for_event: None, asked_tss: None, refused: Vec::new(), feedback: None,
    }
}

fn ride(id: &str, day: Day, sport: Sport, tss: f64) -> Activity {
    let mut a = act(id, day, Some(tss), 3600);
    a.sport = sport;
    a
}

/// A planned easy hour (60 min at 60 % FTP): any easy ride of about that length matches.
fn easy(id: &str, date: Day) -> PlannedSession {
    PlannedSession {
        workout: Some(Workout { name: "Easy hour".into(), blocks: vec![Block::steady(3600, 0.6)], ..Default::default() }),
        ..session(id, date, SessionKind::Workout { workout_kind: K::Endurance })
    }
}

fn easy_ride(id: &str, day: Day, sport: Sport, tss: f64) -> Activity {
    Activity { intensity_factor: Some(0.6), ..ride(id, day, sport, tss) }
}

/// A ride recorded from the session `s`: it carries the session's title as workout name.
fn ride_of(s: &PlannedSession, tss: f64) -> Activity {
    Activity { workout_name: Some(s.title.clone()), ..ride(&format!("r{}", s.date), s.date, Sport::Cycling, tss) }
}

fn status_of(states: &[SessionState], id: &str) -> (SessionStatus, Option<String>) {
    let s = states.iter().find(|s| s.id == id).unwrap();
    (s.status, s.activity_id.clone())
}

#[test]
fn matching_rules() {
    let day = d("2026-11-25");
    let sessions = vec![
        easy("in", day),
        easy("in2", day),
        easy("linked", day.shift(1)),
        easy("missed", day.shift(-1)),
        easy("skip", day.shift(-2)),
        PlannedSession {
            skipped: true,
            ..easy("skipdone", day.shift(-3))
        },
        easy("today", day.shift(5)),
        easy("later", day.shift(6)),
    ];
    let mut sessions = sessions;
    sessions[4].skipped = true;
    let mut explicit = easy_ride("a-explicit", day, Sport::IndoorCycling, 99.0);
    explicit.session_id = Some("linked".into());
    let acts = vec![
        easy_ride("a-out", day, Sport::Cycling, 30.0),
        easy_ride("a-in", day, Sport::IndoorCycling, 20.0),
        explicit,
        easy_ride("a-run", day.shift(-1), Sport::Running, 40.0),
        easy_ride("a-sd", day.shift(-3), Sport::IndoorCycling, 40.0),
    ];
    let st = session_states(&sessions, &acts, &BTreeMap::new(), 0, day.shift(5));
    // Indoor or outdoor is one family (D-46): the largest load first, in date order.
    assert_eq!(
        status_of(&st, "in"),
        (SessionStatus::Done, Some("a-out".into()))
    );
    assert_eq!(
        status_of(&st, "in2"),
        (SessionStatus::Done, Some("a-in".into()))
    );
    assert_eq!(
        status_of(&st, "linked"),
        (SessionStatus::Done, Some("a-explicit".into()))
    );
    assert_eq!(status_of(&st, "missed").0, SessionStatus::Missed);
    assert_eq!(status_of(&st, "skip").0, SessionStatus::Skipped);
    assert_eq!(status_of(&st, "skipdone").0, SessionStatus::Done);
    assert_eq!(status_of(&st, "today").0, SessionStatus::Today);
    assert_eq!(status_of(&st, "later").0, SessionStatus::Planned);
    assert_eq!(
        st.iter().find(|s| s.id == "in").unwrap().done_tss,
        Some(30.0)
    );
}

fn vo2_session(id: &str, day: Day) -> PlannedSession {
    PlannedSession {
        workout: Some(Workout {
            name: "VO2 5x3".into(),
            blocks: vec![Block::steady(600, 0.55), Block::intervals(5, 180, 1.15, 180, 0.5), Block::steady(300, 0.5)],
            ..Default::default()
        }),
        role: Role::Key,
        ..session(id, day, SessionKind::Workout { workout_kind: K::Vo2max })
    }
}

fn z5_ride(id: &str, day: Day) -> Activity {
    let mut a = easy_ride(id, day, Sport::IndoorCycling, 80.0);
    a.analysis = Some(crate::analytics::RideAnalysis { zone_s: Some([0, 600, 0, 0, 0, 900]), ..Default::default() });
    a
}

#[test]
fn easy_ride_does_not_complete_vo2() {
    let day = d("2026-11-25");
    let sessions = vec![vo2_session("v", day)];
    let acts = vec![easy_ride("easy", day, Sport::Cycling, 40.0)];
    let st = session_states(&sessions, &acts, &BTreeMap::new(), 0, day);
    // Today is ridden without it: the plan's session is missed (replan makes it up).
    assert_eq!(status_of(&st, "v"), (SessionStatus::Missed, None));
    // One the rider fixed still stands today.
    for fixed in [
        PlannedSession { pinned: true, ..vo2_session("v", day) },
        PlannedSession { plan_id: None, ..vo2_session("v", day) },
    ] {
        let st = session_states(&[fixed], &acts, &BTreeMap::new(), 0, day);
        assert_eq!(status_of(&st, "v"), (SessionStatus::Today, None));
    }
    // A run is not a ride: still today's.
    let run = vec![easy_ride("run", day, Sport::Running, 40.0)];
    assert_eq!(status_of(&session_states(&sessions, &run, &BTreeMap::new(), 0, day), "v").0, SessionStatus::Today);
    // A ride that resembles it later that day still makes it done.
    let both = vec![easy_ride("easy", day, Sport::Cycling, 40.0), z5_ride("hard", day)];
    let st = session_states(&sessions, &both, &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "v"), (SessionStatus::Done, Some("hard".into())));
}

#[test]
fn refused_ride_is_skipped_for_another() {
    let day = d("2026-11-25");
    let mut s = vo2_session("v", day);
    let acts = vec![z5_ride("first", day), z5_ride("second", day)];
    let st = session_states(std::slice::from_ref(&s), &acts, &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "v").1, Some("first".into()));
    s.refused = vec!["first".into()];
    let st = session_states(std::slice::from_ref(&s), &acts, &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "v").1, Some("second".into()));
    // A refusal holds against an explicit link too.
    let mut linked = z5_ride("first", day);
    linked.session_id = Some("v".into());
    let st = session_states(std::slice::from_ref(&s), &[linked], &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "v"), (SessionStatus::Missed, None));
}

#[test]
fn count_this_ride_overrides_auto_match() {
    let day = d("2026-11-25");
    let a = vo2_session("a", day);
    let ride = z5_ride("r", day);
    let st = session_states(std::slice::from_ref(&a), std::slice::from_ref(&ride), &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a").1, Some("r".into()));
    // B counts the ride: B is done, A is not.
    let b = PlannedSession { activity_id: Some("r".into()), ..vo2_session("b", day.shift(1)) };
    let st = session_states(&[a.clone(), b.clone()], std::slice::from_ref(&ride), &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "b").1, Some("r".into()));
    assert_eq!(status_of(&st, "a"), (SessionStatus::Missed, None));
    // Even when the ride's own link points at A.
    let linked = Activity { session_id: Some("a".into()), ..ride };
    let st = session_states(&[a, b], &[linked], &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "b").1, Some("r".into()));
    assert_eq!(status_of(&st, "a").0, SessionStatus::Missed);
}

#[test]
fn refusal_holds_against_links_and_frees_the_ride() {
    let day = d("2026-11-25");
    let ride = z5_ride("r", day);
    // Against the session's own pick (activity_id).
    let picked = PlannedSession { activity_id: Some("r".into()), refused: vec!["r".into()], ..vo2_session("a", day) };
    let st = session_states(&[picked], std::slice::from_ref(&ride), &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a"), (SessionStatus::Missed, None));
    // A ride recorded from A, refused by A, can match B that day.
    let a = PlannedSession { refused: vec!["r".into()], ..vo2_session("a", day) };
    let b = vo2_session("b", day);
    let from_a = Activity { session_id: Some("a".into()), ..ride };
    let st = session_states(&[a, b], &[from_a], &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a"), (SessionStatus::Missed, None));
    assert_eq!(status_of(&st, "b").1, Some("r".into()));
}

#[test]
fn library_session_uses_library_workout() {
    let day = d("2026-11-25");
    let w = vo2_session("x", day).workout.unwrap();
    let library = BTreeMap::from([("W".to_string(), w)]);
    let s = session("lib", day, SessionKind::Library { workout_id: "W".into() });
    let easy_ride = easy_ride("easy", day, Sport::Cycling, 40.0);
    let st = session_states(std::slice::from_ref(&s), &[easy_ride], &library, 0, day);
    assert_eq!(status_of(&st, "lib"), (SessionStatus::Missed, None));
    let st = session_states(std::slice::from_ref(&s), &[z5_ride("hard", day)], &library, 0, day);
    assert_eq!(status_of(&st, "lib").1, Some("hard".into()));
}

#[test]
fn matching_uses_each_activity_once_and_prefers_load() {
    let day = d("2026-11-25");
    let sessions = vec![
        easy("a", day),
        easy("b", day),
    ];
    let acts = vec![
        easy_ride("small", day, Sport::Cycling, 20.0),
        easy_ride("big", day, Sport::Cycling, 80.0),
    ];
    let st = session_states(&sessions, &acts, &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a").1, Some("big".into()));
    assert_eq!(status_of(&st, "b").1, Some("small".into()));
    // A third session that day stays open.
    let mut s3 = sessions.clone();
    s3.push(easy("c", day));
    let st = session_states(&s3, &acts, &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "c").0, SessionStatus::Missed);
    // An activity linked to another session is not taken by day; the session link wins.
    let mut linked = easy_ride("l", day, Sport::IndoorCycling, 50.0);
    linked.session_id = Some("b".into());
    let st = session_states(&sessions, &[linked.clone()], &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a").0, SessionStatus::Missed);
    assert_eq!(status_of(&st, "b").1, Some("l".into()));
    let mut sa = sessions.clone();
    sa[0].activity_id = Some("l".into());
    linked.session_id = None;
    let st = session_states(&sa, &[linked], &BTreeMap::new(), 0, day);
    assert_eq!(status_of(&st, "a").1, Some("l".into()));
    assert_eq!(status_of(&st, "b").0, SessionStatus::Missed);
    // Deleted sessions are left out.
    let mut sd = sessions;
    sd[1].deleted = true;
    assert_eq!(session_states(&sd, &acts, &BTreeMap::new(), 0, day).len(), 1);
}

// ---------------------------------------------------------------------------
// Ease
// ---------------------------------------------------------------------------

#[test]
fn ease_and_undo() {
    let mut s = session(
        "k",
        d("2026-11-25"),
        SessionKind::Workout {
            workout_kind: K::Threshold,
        },
    );
    s.role = Role::Key;
    s.intensity = 3;
    s.target_tss = 80.0;
    s.title = "Threshold".into();
    let rider = RiderProfile::default();
    let prof = TrainingProfile::default();
    let e = ease(&s, &rider, &prof);
    assert_eq!(
        e.kind,
        SessionKind::Workout {
            workout_kind: K::SweetSpot
        }
    );
    assert_eq!(
        (e.duration_min, e.date, e.intensity, e.role),
        (60, s.date, 2, Role::Key)
    );
    assert!(e.target_tss < 80.0 * 0.8 * 1.15, "{}", e.target_tss);
    assert!(e.workout.is_some() && e.format_id.is_some());
    assert_eq!(e.eased_from.as_ref().unwrap().title, "Threshold");
    // Easing twice keeps the first original.
    let e2 = ease(&e, &rider, &prof);
    assert_eq!(
        e2.kind,
        SessionKind::Workout {
            workout_kind: K::Tempo
        }
    );
    assert_eq!(e2.eased_from, e.eased_from);
    assert_eq!(undo_ease(&e2), s);
    assert_eq!(undo_ease(&s), s);
    // Deterministic.
    assert_eq!(ease(&s, &rider, &prof), e);
    // Tests and events become an endurance workout; intensity stays ≥ 1.
    for k in [SessionKind::FtpTest, SessionKind::Event] {
        let mut t = session("t", s.date, k);
        t.intensity = 1;
        let e = ease(&t, &rider, &prof);
        assert_eq!(
            e.kind,
            SessionKind::Workout {
                workout_kind: K::Endurance
            }
        );
        assert_eq!(e.intensity, 1);
        assert_eq!(undo_ease(&e).kind, t.kind);
    }
}

#[test]
fn easier_never_harder_for_any_kind() {
    let rider = RiderProfile::default();
    let prof = TrainingProfile::default();
    let kinds = [
        K::Recovery,
        K::Endurance,
        K::Tempo,
        K::SweetSpot,
        K::Threshold,
        K::Vo2max,
        K::Anaerobic,
        K::Mixed,
        K::Openers,
    ];
    let mut bases: Vec<Option<K>> = kinds.iter().copied().map(Some).collect();
    bases.push(None); // a test, an event (or a library FTP test)
    for base in bases {
        for (dur, base_if) in [(30, 0.5), (45, 0.6), (60, 0.7), (90, 0.8), (120, 0.75)] {
            for intensity in [1u8, 3, 5] {
                let mut s = session(
                    "x",
                    d("2026-11-25"),
                    SessionKind::Library {
                        workout_id: "w".into(),
                    },
                );
                s.duration_min = dur;
                s.intensity = intensity;
                s.target_tss = (tss_at(dur, base_if) * 10.0).round() / 10.0;
                for kind in [
                    s.kind.clone(),
                    base.map_or(SessionKind::FtpTest, |k| SessionKind::Workout {
                        workout_kind: k,
                    }),
                ] {
                    let s = PlannedSession { kind, ..s.clone() };
                    let e = ease_from_kind(&s, base, &rider, &prof);
                    let SessionKind::Workout { workout_kind: ek } = e.kind else {
                        panic!("eased to a workout");
                    };
                    let ctx = format!("{base:?} {dur} min IF {base_if} i{intensity} → {ek:?}");
                    assert!(
                        e.target_tss <= s.target_tss,
                        "{ctx}: {} > {}",
                        e.target_tss,
                        s.target_tss
                    );
                    let max_rank = base.map_or(kind_rank(K::Endurance), kind_rank);
                    assert!(kind_rank(ek) <= max_rank, "{ctx}");
                    assert!(e.intensity <= intensity.max(1), "{ctx}");
                    assert!(e.workout.is_some(), "{ctx}");
                    if base == Some(K::Recovery) {
                        assert_eq!(ek, K::Recovery, "{ctx}");
                    }
                    assert_eq!(undo_ease(&e), s, "{ctx}");
                }
            }
        }
    }
}

#[test]
fn can_ease_rules() {
    let mut s = session(
        "r",
        d("2026-11-25"),
        SessionKind::Workout {
            workout_kind: K::Recovery,
        },
    );
    s.intensity = 1;
    assert!(!can_ease(&s, ease_base(&s), false));
    s.intensity = 2;
    assert!(can_ease(&s, ease_base(&s), false));
    assert!(!can_ease(&s, ease_base(&s), true));
    let lib = PlannedSession {
        intensity: 1,
        ..manual("m", s.date, 30, 15.0, Role::Easy)
    };
    // A library recovery ride (the category known to src-tauri) at the floor: no.
    assert!(!can_ease(&lib, Some(K::Recovery), false));
    assert!(can_ease(&lib, Some(K::Endurance), false));
    let ev = session("e", s.date, SessionKind::Event);
    assert!(!can_ease(&ev, ease_base(&ev), false));
    // Recovery-role library rides step down from Recovery, not up to Endurance.
    let mut o = session("o", s.date, SessionKind::Library { workout_id: "w".into() });
    o.role = Role::Recovery;
    assert_eq!(ease_base(&o), Some(K::Recovery));
    // session_states fills it.
    let states = session_states(&[s.clone(), ev], &[], &BTreeMap::new(), 0, d("2026-11-24"));
    assert!(states[0].can_ease && !states[1].can_ease);
}

// ---------------------------------------------------------------------------
// Week fitting helpers
// ---------------------------------------------------------------------------

fn plan8() -> (Plan, Vec<PlannedSession>) {
    let r = req(weeks(8), grid4());
    let draft = generate(&input(r.clone())).unwrap();
    store(&draft, r)
}

/// A library workout scheduled by hand (`planId: null`).
fn manual(id: &str, date: Day, min: u32, tss: f64, role: Role) -> PlannedSession {
    PlannedSession {
        plan_id: None,
        role,
        duration_min: min,
        target_tss: tss,
        ..session(
            id,
            date,
            SessionKind::Library {
                workout_id: format!("w-{id}"),
            },
        )
    }
}

// ---------------------------------------------------------------------------
// Signals
// ---------------------------------------------------------------------------

/// Form with a given TSB at a given CTL.
fn form(tsb: f64, ctl: f64) -> FormNow {
    let pct = form_pct(tsb, ctl);
    FormNow {
        ctl,
        atl: ctl - tsb,
        tsb,
        form_pct: pct,
        band: FormBand::of(pct),
        ramp_per_week: 0.0,
    }
}

#[test]
fn signal_thresholds() {
    let today = d("2026-11-25");
    let mut s = session(
        "t",
        today,
        SessionKind::Workout {
            workout_kind: K::Threshold,
        },
    );
    s.role = Role::Key;
    let sessions = vec![s.clone()];
    let base = SignalInput {
        form: Some(form(-20.0, 55.0)), // −36 %
        monotony: Some(2.1),
        activities: &[],
        sessions: &sessions,
        library: &BTreeMap::new(),
        tz_offset_min: 0,
        today,
    };
    let kinds: Vec<SignalKind> = signals(&base).iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        vec![SignalKind::FormLow, SignalKind::MonotonyHigh]
    );
    let msg = fatigue(&base).unwrap();
    assert!(msg.contains("36 %"), "{msg}");
    assert_eq!(fatigue(&SignalInput { form: Some(form(-30.0, 100.0)), monotony: None, ..base }), None);
    let calm = SignalInput {
        form: Some(form(-30.0, 100.0)), // −30 %
        monotony: Some(2.0),
        ..base
    };
    assert!(signals(&calm).is_empty());
    // No session today, an eased one, or a recovery ride: no signals.
    let rest: Vec<PlannedSession> = vec![PlannedSession {
        date: today.shift(1),
        ..s.clone()
    }];
    assert!(
        signals(&SignalInput {
            sessions: &rest,
            ..base
        })
        .is_empty()
    );
    let rec = vec![session(
        "r",
        today,
        SessionKind::Workout {
            workout_kind: K::Recovery,
        },
    )];
    assert!(
        signals(&SignalInput {
            sessions: &rec,
            ..base
        })
        .is_empty()
    );
    let eased = vec![ease(
        &s,
        &RiderProfile::default(),
        &TrainingProfile::default(),
    )];
    assert!(
        signals(&SignalInput {
            sessions: &eased,
            ..base
        })
        .is_empty()
    );
    // Done today: no signals.
    let acts = vec![Activity { workout_name: Some("t".into()), ..ride("a", today, Sport::IndoorCycling, 60.0) }];
    assert!(
        signals(&SignalInput {
            activities: &acts,
            ..base
        })
        .is_empty()
    );
}

#[test]
fn rpe_rule() {
    let today = d("2026-11-25");
    let mut a = act("x", today, Some(64.0), 3600);
    a.intensity_factor = Some(0.8);
    // 1 + 9 × (0.35 / 0.65) ≈ 5.85
    assert!((expected_rpe(&a).unwrap() - 5.846).abs() < 0.01);
    a.intensity_factor = None;
    assert!((expected_rpe(&a).unwrap() - 5.846).abs() < 0.01); // √(64/100) = 0.8
    a.moving_s = 4 * 3600;
    a.tss = Some(256.0);
    assert!((expected_rpe(&a).unwrap() - 6.846).abs() < 0.01); // +0.5 × 2 h
    let rated = |id: &str, back: i32, rpe: u8| {
        let mut a = act(id, today.shift(-back), Some(64.0), 3600);
        a.intensity_factor = Some(0.8);
        a.rpe = Some(rpe);
        a
    };
    let mut s = session(
        "t",
        today,
        SessionKind::Workout {
            workout_kind: K::SweetSpot,
        },
    );
    s.role = Role::Key;
    let sessions = vec![s];
    let run = |acts: &[Activity]| -> Vec<SignalKind> {
        signals(&SignalInput {
            form: None,
            monotony: None,
            activities: acts,
            sessions: &sessions,
            library: &BTreeMap::new(),
            tz_offset_min: 0,
            today,
        })
        .iter()
        .map(|s| s.kind)
        .collect()
    };
    // Three rides at RPE 8 (excess ≈ 2.15): flag.
    let three = vec![rated("a", 1, 8), rated("b", 3, 8), rated("c", 5, 8)];
    assert_eq!(run(&three), vec![SignalKind::RpeHigh]);
    // Only two: no flag.
    assert!(run(&three[..2]).is_empty());
    // One older than 14 days doesn't count.
    let old = vec![rated("a", 1, 8), rated("b", 3, 8), rated("c", 14, 8)];
    assert!(run(&old).is_empty());
    // Mean excess pulled under 1.5 by easy-feeling rides.
    let mixed = vec![
        rated("a", 1, 8),
        rated("b", 2, 8),
        rated("c", 3, 8),
        rated("d", 4, 4),
        rated("e", 5, 4),
    ];
    assert!(run(&mixed).is_empty());
}

// ---------------------------------------------------------------------------
// Projection and export
// ---------------------------------------------------------------------------

#[test]
fn projection_continues_the_fitness_series() {
    let today = d("2026-11-25");
    let days: Vec<DayLoad> = (0..30)
        .map(|i| DayLoad {
            date: today.shift(i - 29),
            load: 60.0,
            ..Default::default()
        })
        .collect();
    let series = fitness_series(&days, 40.0, 40.0);
    let ft = *series.last().unwrap();
    // No plan: projection[0] = today, then the series continued with zero load.
    let p = projection(Some(ft), &[], &[], today, 10);
    assert_eq!(p.len(), 11);
    assert_eq!(p[0], ft);
    let mut ext = days.clone();
    ext.extend((1..=10).map(|i| DayLoad {
        date: today.shift(i),
        ..Default::default()
    }));
    let full = fitness_series(&ext, 40.0, 40.0);
    for (a, b) in p.iter().zip(&full[29..]) {
        assert!(
            (a.ctl - b.ctl).abs() < 1e-9
                && (a.atl - b.atl).abs() < 1e-9
                && (a.tsb - b.tsb).abs() < 1e-9
        );
        assert_eq!(a.date, b.date);
    }
    // Planned sessions: today's (not done) and tomorrow's count; skipped and done don't.
    let ind = SessionKind::Workout {
        workout_kind: K::Endurance,
    };
    let mut skipped = session("sk", today.shift(2), ind.clone());
    skipped.skipped = true;
    let sessions = vec![
        session("t", today, ind.clone()),
        session("n", today.shift(1), ind.clone()),
        skipped,
        session("dn", today.shift(3), ind.clone()),
    ];
    let states = vec![SessionState {
        id: "dn".into(),
        status: SessionStatus::Done,
        activity_id: None,
        done_tss: None,
        can_ease: false,
    }];
    let p = projection(Some(ft), &sessions, &states, today, 4);
    assert_eq!(p[0].load, ft.load + 50.0);
    assert!(p[0].ctl > ft.ctl);
    assert_eq!(p[1].load, 50.0);
    assert_eq!((p[2].load, p[3].load, p[4].load), (0.0, 0.0, 0.0));
    let mut ext = days;
    ext.last_mut().unwrap().load += 50.0;
    ext.push(DayLoad {
        date: today.shift(1),
        load: 50.0,
        ..Default::default()
    });
    let full = fitness_series(&ext, 40.0, 40.0);
    assert!((p[1].ctl - full[30].ctl).abs() < 1e-9 && (p[0].ctl - full[29].ctl).abs() < 1e-9);
    // Today's session missed (the day ridden without it, made up later) does not count.
    let missed = vec![SessionState { id: "t".into(), status: SessionStatus::Missed, ..states[0].clone() }];
    assert_eq!(projection(Some(ft), &sessions, &missed, today, 0)[0].load, ft.load);
    // Without fitness: starts at zero.
    assert_eq!(projection(None, &[], &[], today, 0)[0].ctl, 0.0);
}

#[test]
fn export_names_follow_weeks_and_days() {
    let mut g = grid4();
    g[6] = slot(180);
    let mut r = req(weeks(4), g);
    r.ftp_tests = true;
    let mut i = input(r.clone());
    i.with_workouts = true;
    let draft = generate(&i).unwrap();
    let (plan, mut sessions) = store(&draft, r);
    let names = export_names(&plan, &sessions);
    // 4 days × 4 weeks; a session without a workout (an event) is left out.
    assert_eq!(names.len(), 16);
    let mut ev = sessions.clone();
    let sun = ev.iter().position(|s| s.date.weekday() == 6).unwrap();
    ev[sun].kind = SessionKind::Event;
    ev[sun].workout = None;
    assert_eq!(export_names(&plan, &ev).len(), 15);
    assert!(
        names[0].0.starts_with("Week01/Week01_Day2_Ramp_test"),
        "{}",
        names[0].0
    );
    assert!(
        names
            .iter()
            .all(|(n, _)| n.ends_with(".zwo") && !n.contains(' ') && !n.contains('·'))
    );
    assert!(
        names
            .iter()
            .any(|(n, _)| n.starts_with("Week04/Week04_Day4_"))
    );
    // A moved session uses its new date; a second one on a day gets _2.
    let i2 = sessions
        .iter()
        .position(|s| s.date == d(MON).shift(3))
        .unwrap();
    sessions[i2].date = d(MON).shift(1);
    sessions[i2].title = "Ramp test".into();
    let names = export_names(&plan, &sessions);
    assert!(
        names
            .iter()
            .any(|(n, _)| n == "Week01/Week01_Day2_Ramp_test_2.zwo"),
        "{names:?}"
    );
    // Other plans' and deleted sessions are left out.
    sessions.iter_mut().for_each(|s| s.deleted = true);
    assert!(export_names(&plan, &sessions).is_empty());
}

// ---------------------------------------------------------------------------
// Week grid edit (regrid)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Rolling availability (D-37)
// ---------------------------------------------------------------------------

fn av(date: Day, slot: DaySlot) -> Availability {
    Availability {
        date,
        updated_at: 1,
        deleted: false,
        slot,
    }
}

#[test]
fn slot_in_force_prefers_the_override() {
    let (plan, _) = plan8();
    let ws = plan.weeks[2].start;
    let thu = ws.shift(3);
    assert_eq!(slot_in_force(&plan, &[], thu), slot(75));
    let o = [av(thu, slot(0))];
    assert!(!slot_in_force(&plan, &o, thu).is_ride());
    assert_eq!(slot_in_force(&plan, &o, ws.shift(1)), slot(60));
    // A deleted override is ignored; the newest live one wins.
    let mut del = av(thu, slot(0));
    del.deleted = true;
    assert_eq!(slot_in_force(&plan, &[del], thu), slot(75));
    let mut newer = av(thu, slot(120));
    newer.updated_at = 5;
    assert_eq!(slot_in_force(&plan, &[av(thu, slot(0)), newer], thu), slot(120));
    // JSON shape.
    let j = serde_json::to_value(av(thu, slot(90))).unwrap();
    assert_eq!(j["date"], serde_json::json!(thu.to_string()));
    assert_eq!(j["slot"], serde_json::json!({ "ride": true, "minutes": 90 }));
    assert!(j.get("updatedAt").is_some());
}

// ---------------------------------------------------------------------------
// Originals and Reset week (D-47)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Rest days (D-53)
// ---------------------------------------------------------------------------

/// 7 available days; Sat 90, Sun 180, the rest 60.
fn grid7() -> [DaySlot; 7] {
    [
        slot(60),
        slot(60),
        slot(60),
        slot(60),
        slot(60),
        slot(90),
        slot(180),
    ]
}

fn rest7(exp: Experience, rest_days: Option<u8>, weeks_n: u32) -> (GenInput, PlanDraft) {
    let mut r = req(weeks(weeks_n), grid7());
    r.rest_days = rest_days;
    r.ftp_tests = true;
    let mut i = input(r);
    i.profile.experience = exp;
    let p = generate(&i).unwrap();
    (i, p)
}

/// Longest run of consecutive ridden days in the plan.
fn longest_streak(p: &PlanDraft) -> u32 {
    let mut days: Vec<Day> = p.sessions.iter().map(|s| s.date).collect();
    days.sort();
    days.dedup();
    let (mut best, mut run) = (0, 0);
    for (i, day) in days.iter().enumerate() {
        run = if i > 0 && day.since(days[i - 1]) == 1 { run + 1 } else { 1 };
        best = best.max(run);
    }
    best
}

#[test]
fn seven_available_days_keep_rest_days_and_cap_streaks() {
    for (exp, base, cap) in [
        (Experience::None, 2, 3),
        (Experience::UnderOne, 2, 4),
        (Experience::OneToThree, 2, 4),
        (Experience::ThreePlus, 1, 4),
    ] {
        let (i, p) = rest7(exp, None, 12);
        assert!(longest_streak(&p) <= cap, "{exp:?}: streak {}", longest_streak(&p));
        for w in &p.weeks {
            let rides = p
                .sessions
                .iter()
                .filter(|s| s.date >= w.start && s.date < w.start.shift(7))
                .count() as u32;
            let want = base + u32::from(w.phase == Phase::Recovery);
            assert!(7 - rides >= want, "{exp:?} week {} ({:?}): {rides} rides", w.index, w.phase);
            let (min_rest, max_streak) = rest_policy(&i.profile, &i.request, w.phase);
            assert_eq!((min_rest, max_streak), (want, cap));
        }
    }
}

#[test]
fn rest_days_override_and_old_json() {
    let (_, p) = rest7(Experience::ThreePlus, Some(3), 8);
    for w in &p.weeks {
        let rides = p
            .sessions
            .iter()
            .filter(|s| s.date >= w.start && s.date < w.start.shift(7))
            .count();
        assert!(rides <= 4, "week {}: {rides} rides", w.index);
    }
    // Out-of-range values are clamped.
    let mut r = req(weeks(4), grid7());
    r.rest_days = Some(9);
    let pr = TrainingProfile::default();
    assert_eq!(rest_policy(&pr, &r, Phase::Build).0, 3);
    r.rest_days = Some(0);
    assert_eq!(rest_policy(&pr, &r, Phase::Build).0, 1);
    // Old stored plans (no field) load as Auto.
    let mut v = serde_json::to_value(req(weeks(4), grid7())).unwrap();
    v.as_object_mut().unwrap().remove("restDays");
    let back: PlanRequest = serde_json::from_value(v).unwrap();
    assert_eq!(back.rest_days, None);
}

#[test]
fn rest_follows_the_hard_days_and_is_deterministic() {
    let (i, p) = rest7(Experience::OneToThree, None, 12);
    assert_eq!(p, generate(&i).unwrap());
    // In loading weeks (not the one before the last test, which may rest earlier to
    // keep the streak cap) every rest day comes right after a key, the long ride or a test,
    // or ends the longest run of riding days allowed (four).
    for w in p.weeks.iter().filter(|w| w.index > 1 && w.index < 11 && w.phase != Phase::Recovery) {
        for k in 0..7 {
            let day = w.start.shift(k);
            if p.sessions.iter().any(|s| s.date == day) {
                continue;
            }
            let before = p.sessions.iter().find(|s| s.date == day.shift(-1));
            let run_over = (1..=4).all(|b| p.sessions.iter().any(|s| s.date == day.shift(-b)));
            assert!(
                run_over || before.is_some_and(|s| matches!(s.role, Role::Key | Role::Long | Role::Test)),
                "week {} day {k}: rest after {before:?}",
                w.index
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Group rides (D-56)
// ---------------------------------------------------------------------------

#[test]
fn group_ride_load_and_role() {
    let day = d(MON);
    let s = group_ride("g".into(), 1, day, "Club ride".into(), 120, GroupFeel::Steady);
    assert_eq!(s.target_tss, 98.0);
    assert_eq!(s.role, Role::Long);
    assert!(s.is_hard());
    assert_eq!((s.plan_id.clone(), s.planned_date, s.intensity), (None, day, 3));
    assert!(s.workout.is_none() && s.format_id.is_none());
    let e = group_ride("e".into(), 1, day, "Easy".into(), 90, GroupFeel::Easy);
    assert_eq!(e.role, Role::Easy);
    assert!(!e.is_hard());
}

#[test]
fn group_ride_serde() {
    let k = SessionKind::GroupRide { feel: GroupFeel::Hard };
    let j = serde_json::to_string(&k).unwrap();
    assert_eq!(j, r#"{"type":"groupRide","feel":"hard"}"#);
    assert_eq!(serde_json::from_str::<SessionKind>(&j).unwrap(), k);
}

#[test]
fn group_ride_matches_outdoor_only() {
    let day = d(MON);
    let g = group_ride("g".into(), 1, day, "Club".into(), 120, GroupFeel::Steady);
    let indoor = ride("in", day, Sport::IndoorCycling, 50.0);
    let states = session_states(std::slice::from_ref(&g), std::slice::from_ref(&indoor), &BTreeMap::new(), 0, day.shift(1));
    assert_eq!(status_of(&states, "g").0, SessionStatus::Missed);
    let road = ride("out", day, Sport::Cycling, 60.0);
    let states = session_states(&[g], &[indoor, road], &BTreeMap::new(), 0, day.shift(1));
    assert_eq!(status_of(&states, "g"), (SessionStatus::Done, Some("out".into())));
}

#[test]
fn group_ride_claims_outdoor_ride_before_plan_session() {
    let day = d(MON);
    let g = group_ride("g".into(), 1, day, "Club".into(), 120, GroupFeel::Steady);
    // An easy outdoor ride the plain easy session also resembles: only the order decides.
    let road = easy_ride("out", day, Sport::Cycling, 60.0);
    let today = day.shift(1);
    // A skipped plan session sorts before the group ride in input order.
    let mut skipped = easy("plan", day);
    skipped.skipped = true;
    let states = session_states(&[skipped, g.clone()], std::slice::from_ref(&road), &BTreeMap::new(), 0, today);
    assert_eq!(status_of(&states, "g"), (SessionStatus::Done, Some("out".into())));
    assert_eq!(status_of(&states, "plan").0, SessionStatus::Skipped);
    // A not-skipped plan session before the group ride: the group ride still takes it.
    let plain = easy("plan", day);
    let states = session_states(&[plain, g], &[road], &BTreeMap::new(), 0, today);
    assert_eq!(status_of(&states, "g"), (SessionStatus::Done, Some("out".into())));
    assert_eq!(status_of(&states, "plan").0, SessionStatus::Missed);
}

// ---------------------------------------------------------------------------
// A group ride proposes a week refit (D-56)
// ---------------------------------------------------------------------------


// ---------------------------------------------------------------------------
// The automatic plan (D-34) and races (D-61)
// ---------------------------------------------------------------------------

/// Every day but Monday and Friday, long on Sunday.
fn grid5() -> [DaySlot; 7] {
    [slot(0), slot(75), slot(75), slot(75), slot(0), slot(90), slot(180)]
}

/// A running plan: its sessions, rides and the rider's days off.
struct Run {
    plan: Plan,
    sessions: Vec<PlannedSession>,
    rides: Vec<Activity>,
    overrides: Vec<Availability>,
    fatigue: Option<String>,
    profile: TrainingProfile,
    /// The load the plan started from.
    current: CurrentLoad,
    /// The Dashboard's fitness of the day replanned.
    fitness: Option<Fitness>,
}

impl Run {
    fn new(request: PlanRequest) -> Run {
        let mut i = input(request.clone());
        i.with_workouts = true;
        let (plan, sessions) = store(&generate(&i).unwrap(), request);
        Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None }
    }

    fn plan8() -> Run {
        Run::new(req(weeks(8), grid5()))
    }

    /// Replans on `today` and applies it.
    fn go(&mut self, today: Day) -> Replan {
        let i = input(self.plan.request.clone());
        let r = replan(&ReplanInput {
            plan: &self.plan,
            sessions: &self.sessions,
            activities: &self.rides,
            library: &BTreeMap::new(),
            overrides: &self.overrides,
            tz_offset_min: 0,
            today,
            profile: self.profile.clone(),
            rider: i.rider,
            current: self.current.clone(),
            fitness: self.fitness.filter(|f| f.date == today),
            fatigue: self.fatigue.clone(),
            recent_zones: recent_zones(&self.rides, 0, today),
            with_workouts: true,
        })
        .unwrap();
        self.sessions.retain(|s| !r.remove.contains(&s.id) && !r.write.iter().any(|w| w.id == s.id));
        self.sessions.extend(r.write.iter().cloned());
        self.sessions.sort_by_key(|s| (s.date, s.id.clone()));
        self.plan = r.plan.clone();
        r
    }

    fn on(&self, day: Day) -> Option<&PlannedSession> {
        let v: Vec<_> = self.sessions.iter().filter(|s| s.date == day && !s.skipped).collect();
        assert!(v.len() <= 1, "{day}: {} sessions", v.len());
        v.first().copied()
    }

    fn week(&self, monday: Day) -> Vec<&PlannedSession> {
        self.sessions.iter().filter(|s| s.date.week_start() == monday && !s.skipped).collect()
    }

    /// Rides everything planned on `from..to` as planned.
    fn ride_all(&mut self, from: Day, to: Day) {
        for s in self.sessions.iter().filter(|s| s.date >= from && s.date < to) {
            self.rides.push(ride_of(s, s.target_tss));
        }
    }

    fn set(&mut self, id: &str, f: impl FnOnce(&mut PlannedSession)) {
        f(self.sessions.iter_mut().find(|s| s.id == id).unwrap());
    }

    /// The week's keys from `today` on.
    fn hard_days_apart(&self, monday: Day, today: Day) {
        let v: Vec<PlannedSession> = self.week(monday).into_iter().filter(|s| s.role != Role::Long && s.date >= today).cloned().collect();
        no_adjacent_hard(&v);
    }
}

#[test]
fn replan_of_an_untouched_plan_changes_nothing_twice() {
    let mut r = Run::plan8();
    let mon = d(MON);
    let first = r.go(mon);
    assert!(first.remove.is_empty());
    for k in 0..28 {
        let day = mon.shift(k);
        r.go(day);
        let again = r.go(day);
        assert!(again.write.is_empty() && again.remove.is_empty(), "{day}: {again:?}");
        // Ridden as planned: the week's sessions stay where they are.
        if let Some(s) = r.on(day).cloned() {
            r.rides.push(ride_of(&s, s.target_tss));
        }
        let after = r.go(day);
        let sunday = day.week_start().shift(6);
        for w in after.write.iter().filter(|w| w.date <= sunday) {
            assert!(!w.is_hard(), "{day}: {} {} rewritten", w.date, w.title);
        }
    }
}

#[test]
fn a_missed_key_finds_another_day() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let keys: Vec<Day> = r.week(mon).iter().filter(|s| s.role == Role::Key).map(|s| s.date).collect();
    assert_eq!(keys.len(), 2, "sweet spot base weeks have two keys");
    // Everything before the first key ridden, the key itself missed.
    r.ride_all(mon, keys[0]);
    let next = keys[0].shift(1);
    r.go(next);
    let ahead: Vec<Day> = r.week(mon).iter().filter(|s| s.date >= next && s.role == Role::Key).map(|s| s.date).collect();
    assert!(!ahead.is_empty() && ahead.iter().all(|k| *k >= next), "{ahead:?}");
    r.hard_days_apart(mon, next);
}

#[test]
fn a_moved_session_stays_and_reset_gives_it_back() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let key = r.week(mon).into_iter().find(|s| s.role == Role::Key).unwrap().clone();
    // Onto Friday, a day off: the rider's choice wins, today and after.
    let fri = mon.shift(4);
    r.set(&key.id, |s| {
        s.date = fri;
        s.pinned = true;
    });
    for k in 0..4 {
        r.go(mon.shift(k));
        let s = r.on(fri).unwrap();
        assert_eq!((s.id.as_str(), &s.workout), (key.id.as_str(), &key.workout));
        // No other key next to it, and the week doesn't gain one.
        for n in [fri.shift(-1), fri.shift(1)] {
            assert!(r.on(n).is_none_or(|s| s.role != Role::Key));
        }
        assert!(r.week(mon).iter().filter(|s| s.date >= mon.shift(k) && s.role == Role::Key).count() <= 2);
    }
    // Reset: the plan decides again, and Friday is a day off.
    r.set(&key.id, |s| s.pinned = false);
    r.go(mon);
    assert!(r.on(fri).is_none());
    assert_eq!(r.week(mon).iter().filter(|s| s.role == Role::Key).count(), 2);
}

#[test]
fn a_tired_rider_rides_easy_and_the_key_stays_eased() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let key = r.week(mon).into_iter().find(|s| s.role == Role::Key).unwrap().clone();
    r.ride_all(mon, key.date);
    r.fatigue = Some("your form is very low (-36 %)".into());
    r.go(key.date);
    let s = r.on(key.date).unwrap().clone();
    assert!(!s.is_hard() && s.target_tss < key.target_tss, "{s:?}");
    assert!(s.auto_note.as_deref().unwrap().contains("36 %"));
    let was = s.eased_from.as_ref().unwrap();
    assert_eq!(was.title, key.title);
    // The week keeps its other key only.
    assert!(r.week(mon).iter().filter(|s| s.role == Role::Key).count() <= 2);
    // Settled for the day.
    let again = r.go(key.date);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    // The rider wants it anyway: kept, only warned about.
    let id = s.id.clone();
    r.set(&id, |s| {
        *s = PlannedSession { pinned: true, auto_note: None, ..undo_ease(s) };
    });
    r.go(key.date);
    assert_eq!(r.on(key.date).unwrap().title, key.title);
}

#[test]
fn availability_changes_are_followed() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let long = r.week(mon).into_iter().find(|s| s.role == Role::Long).unwrap().clone();
    r.overrides.push(Availability { date: long.date, updated_at: 1, deleted: false, slot: slot(0) });
    r.go(mon);
    assert!(r.on(long.date).is_none());
    assert_eq!(r.week(mon).iter().filter(|s| s.role == Role::Long).count(), 1);
    for s in r.week(mon) {
        assert!(s.duration_min <= r.plan.slot_on(s.date).min());
    }
    // A short day gets a short session.
    let day = r.week(mon)[0].date;
    r.overrides.push(Availability { date: day, updated_at: 1, deleted: false, slot: slot(45) });
    r.go(mon);
    assert!(r.on(day).is_none_or(|s| s.duration_min <= 45));
}

/// Real fitness carries what was ridden (D-53): missed weeks never raise the load and
/// don't empty the plan.
#[test]
fn missed_weeks_neither_raise_nor_empty_the_load() {
    let mon = d(MON);
    let week3 = mon.shift(14);
    let load = |share: f64| {
        let mut r = Run::plan8();
        r.go(mon);
        for s in r.sessions.clone().iter().filter(|s| s.date < week3) {
            if share > 0.0 {
                r.rides.push(ride(&format!("r{}", s.date), s.date, Sport::Cycling, s.target_tss * share));
            }
        }
        r.go(week3);
        r.plan.week_of(week3).unwrap().target_tss
    };
    let (none, half, all) = (load(0.0), load(0.5), load(1.0));
    assert!(none <= half && half <= all, "{none} {half} {all}");
    assert!(none > 0.3 * all, "a missed fortnight doesn't empty the plan: {none} {all}");
}

#[test]
fn one_light_week_is_made_up_by_a_big_one() {
    let mon = d(MON);
    let week3 = mon.shift(14);
    let load = |w1: f64, w2: f64| {
        let mut r = Run::plan8();
        r.go(mon);
        for s in r.sessions.clone().iter().filter(|s| s.date < week3) {
            let share = if s.date < mon.shift(7) { w1 } else { w2 };
            r.rides.push(ride(&format!("r{}", s.date), s.date, Sport::Cycling, s.target_tss * share));
        }
        r.go(week3);
        r.plan.week_of(week3).unwrap().target_tss
    };
    let (normal, made_up) = (load(1.0, 1.0), load(0.55, 1.4));
    assert!(made_up >= 0.95 * normal, "{made_up} of {normal}");
}

#[test]
fn a_week_with_little_time_does_not_lower_the_ones_after() {
    let mon = d(MON);
    let week2 = mon.shift(7);
    let mut r = Run::plan8();
    r.go(mon);
    let before = r.plan.week_of(mon.shift(14)).unwrap().target_tss;
    for k in 0..7 {
        let min = if k == 5 { 60 } else { 0 };
        r.overrides.push(Availability { date: week2.shift(k), updated_at: 1, deleted: false, slot: slot(min) });
    }
    r.go(mon);
    let after = r.plan.week_of(mon.shift(14)).unwrap().target_tss;
    assert!(after >= 0.9 * before, "{after} of {before}");
}

/// Riding hours and TSS of the plan's sessions in a week.
fn week_load(r: &Run, monday: Day) -> (f64, f64) {
    let w = r.week(monday);
    (w.iter().map(|s| f64::from(s.duration_min)).sum::<f64>() / 60.0, w.iter().map(|s| s.target_tss).sum())
}

/// A rider like the app's: 9.5 h a week (CTL 70), two years in, every day free.
fn rider95(slots: [u32; 7]) -> Run {
    let mut q = req(weeks(8), slots.map(slot));
    q.current_hours = Some(9.5);
    q.style = PlanStyle::Polarized;
    q.rest_days = Some(1);
    let mut i = input(q.clone());
    i.profile.experience = Experience::OneToThree;
    i.profile.weekly_hours = 9.5;
    (i.current.ctl, i.current.atl) = (70.0, 70.0);
    i.with_workouts = true;
    let (plan, sessions) = store(&generate(&i).unwrap(), q);
    Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None }
}

#[test]
fn more_time_does_not_mean_longer_or_easier_weeks() {
    let mon = d(MON);
    let week2 = mon.shift(7);
    let run = |slots| {
        let mut r = rider95(slots);
        r.go(mon);
        r
    };
    let some = run([120, 105, 105, 105, 105, 150, 180]);
    let lots = run([255, 195, 210, 225, 240, 225, 240]);
    for w in [mon, week2] {
        let (h, tss) = week_load(&some, w);
        let (h2, tss2) = week_load(&lots, w);
        assert!((9.0..=11.5).contains(&h), "{w}: {h} h");
        assert!(h2 <= h + 0.75, "{w}: {h2} h with all the time, {h} h without");
        // Hard enough: about 52 TSS an hour.
        assert!(tss / h >= 47.0 && tss2 / h2 >= 47.0, "{w}: {} and {} TSS/h", tss / h, tss2 / h2);
    }
    for s in lots.sessions.iter().filter(|s| s.date < mon.shift(28)) {
        let most = match s.role {
            Role::Easy => 150,
            Role::Recovery => 60,
            Role::Key => 120,
            _ => 270,
        };
        assert!(s.duration_min <= most, "{} {:?} {} min", s.date, s.role, s.duration_min);
    }
}

#[test]
fn time_added_mid_week_adds_no_hours_past_the_load() {
    let mon = d(MON);
    let hours = |extra: bool| {
        let mut r = rider95([120, 105, 105, 105, 105, 150, 180]);
        r.go(mon);
        r.ride_all(mon, mon.shift(3));
        let thu = mon.shift(3);
        if extra {
            for k in 3..7 {
                r.overrides.push(Availability { date: mon.shift(k), updated_at: 1, deleted: false, slot: slot(240) });
            }
        }
        r.go(thu);
        week_load(&r, mon).0
    };
    let (usual, more) = (hours(false), hours(true));
    assert!(more <= usual + 1.0, "{more} h, {usual} h with the usual days");
}

#[test]
fn the_load_builds_to_what_the_rider_has_shown_and_no_further() {
    let mon = d(MON);
    let grid = [120, 105, 105, 105, 105, 150, 180];
    let top = |best: Option<f64>, slots: [u32; 7]| {
        let mut r = rider95(slots);
        r.plan.request.length = weeks(16);
        let mut i = input(r.plan.request.clone());
        i.profile.weekly_hours = 9.5;
        i.profile.experience = Experience::OneToThree;
        i.current.weekly_tss = Some(425.0);
        (i.current.ctl, i.current.atl) = (61.0, 61.0);
        i.current.best_weekly_tss = best;
        let p = generate(&i).unwrap();
        assert_eq!(p.weeks[0].start, mon);
        let loading = || p.weeks.iter().filter(|w| !matches!(w.phase, Phase::Recovery | Phase::Taper));
        (loading().map(|w| w.target_tss).fold(0.0, f64::max), loading().map(|w| w.target_min).max().unwrap())
    };
    // Held about 520 a week: the ceiling starts at 650 and grows with the blocks absorbed,
    // 1.5 times at most; the form floor and the ramp cap set the pace.
    let (t, min) = top(Some(520.0), grid);
    assert!((600.0..=1.5 * 650.0).contains(&t), "{t}");
    // All the time in the world adds no hours: they stay the starting ceiling's.
    let (t2, min2) = top(Some(520.0), [300; 7]);
    assert!(t2 <= 1.5 * 650.0, "{t2}");
    assert!(min.max(min2) as f64 <= 650.0 / 57.0 * 60.0 + 15.0, "{min} {min2} min");
    // Nothing known: from the stated 9.5 h (494 TSS).
    let (t, _) = top(None, [300; 7]);
    assert!(t <= 1.5 * 1.25 * 494.0, "{t}");
}

#[test]
fn a_long_ride_does_not_take_a_hard_sessions_place() {
    let mon = d(MON);
    let mut r = rider95([180, 105, 105, 105, 105, 105, 105]);
    r.go(mon);
    // The week's long ride, on Monday, is worth more than 150 TSS.
    assert_eq!(r.on(mon).unwrap().role, Role::Long);
    let long = r.on(mon).cloned().unwrap();
    r.rides.push(ride_of(&long, 170.0));
    r.go(mon.shift(1));
    let left: Vec<Role> = r.week(mon).iter().filter(|s| s.date > mon).map(|s| s.role).collect();
    assert_eq!(left.iter().filter(|x| **x == Role::Key).count(), 2, "{left:?}");
    assert!(!left.contains(&Role::Long), "{left:?}");
}

#[test]
fn no_long_ride_next_to_one_the_rider_moved() {
    let mon = d(MON);
    let mut r = rider95([120, 105, 105, 105, 105, 150, 180]);
    r.go(mon);
    let sun = mon.shift(6);
    // Sunday's long ride goes to the Monday after.
    let id = r.on(sun).unwrap().id.clone();
    r.sessions.retain(|s| s.date != mon.shift(7));
    r.set(&id, |s| {
        s.date = mon.shift(7);
        s.pinned = true;
    });
    for k in 0..7 {
        r.go(mon.shift(k));
        let long: Vec<Day> = r.sessions.iter().filter(|s| s.role == Role::Long).map(|s| s.date).collect();
        assert!(long.windows(2).all(|w| w[1].since(w[0]) >= 2), "{long:?}");
    }
}

#[test]
fn no_half_hour_rides_when_there_is_time() {
    let mon = d(MON);
    let mut r = rider95([120, 105, 105, 105, 105, 150, 180]);
    r.go(mon);
    let rec = mon.shift(21);
    let id = r.week(rec).iter().find(|s| s.role == Role::Long).unwrap().id.clone();
    r.set(&id, |s| {
        s.pinned = true;
        s.duration_min = 180;
        s.target_tss = 155.0;
    });
    r.go(mon);
    let w: Vec<u32> = r.week(rec).iter().map(|s| s.duration_min).collect();
    assert!(w.iter().all(|m| *m >= 45), "{w:?}");
}

/// A loading week carries at most 10 % more than the one before, whatever was ridden.
#[test]
fn riding_more_than_asked_steps_up_by_a_tenth_at_most() {
    let mon = d(MON);
    let next = |best: Option<f64>, rode: f64| {
        let mut q = req(weeks(8), [120, 105, 105, 105, 105, 150, 180].map(slot));
        q.current_hours = Some(4.0); // 208 TSS
        let mut i = input(q.clone());
        i.current = CurrentLoad { best_weekly_tss: best, ..Default::default() };
        let (plan, sessions) = store(&generate(&i).unwrap(), q);
        let rides = [ride("r", mon.shift(1), Sport::Cycling, rode)];
        let r = replan(&ReplanInput {
            plan: &plan,
            sessions: &sessions,
            activities: &rides,
            library: &BTreeMap::new(),
            overrides: &[],
            tz_offset_min: 0,
            today: mon.shift(7),
            profile: i.profile.clone(),
            rider: i.rider.clone(),
            current: i.current.clone(),
            fitness: None,
            fatigue: None,
            recent_zones: None,
            with_workouts: false,
        })
        .unwrap();
        (r.plan.weeks[0].target_tss, r.plan.weeks[1].target_tss)
    };
    // 448 ridden of 208 asked, by a rider who has held 545 or never that much.
    for best in [Some(545.0), None] {
        let (asked, up) = next(best, 448.0);
        assert!(up > asked && up <= 1.1 * asked + 1.0, "{best:?}: {asked} then {up}");
    }
}

/// Riding the plan as asked grows the ceiling by block, half again at most, and the hours
/// stay the starting ceiling's.
#[test]
fn the_ceiling_grows_half_again_at_most() {
    let mon = d(MON);
    let mut q = req(weeks(16), [slot(300); 7]);
    q.current_hours = Some(9.5);
    let mut r = Run::new(q);
    let mut most = 0.0f64;
    for w in 0..16 {
        let ws = mon.shift(7 * w);
        r.go(ws);
        let (h, tss) = week_load(&r, ws);
        assert!(h <= 1.25 * 494.0 / 57.0 + 0.25, "{ws}: {h} h");
        most = most.max(tss);
        r.ride_all(ws, ws.shift(7));
    }
    assert!(most <= 1.5 * 1.25 * 494.0, "{most}");
}

#[test]
fn no_long_ride_the_day_after_last_weeks() {
    let mon = d(MON);
    // Monday and Sunday have the most time.
    let mut r = rider95([255, 105, 105, 105, 105, 150, 240]);
    r.go(mon);
    let long: Vec<Day> = r.sessions.iter().filter(|s| s.role == Role::Long).map(|s| s.date).collect();
    assert!(long.windows(2).all(|w| w[1].since(w[0]) >= 2), "{long:?}");
}

#[test]
fn a_trained_rider_gets_two_hard_sessions() {
    let mon = d(MON);
    let mut r = rider95([120, 105, 105, 105, 105, 150, 180]);
    r.go(mon);
    for w in [1, 2] {
        let keys: Vec<_> = r.week(mon.shift(7 * w)).into_iter().filter(|s| s.role == Role::Key).collect();
        assert_eq!(keys.len(), 2, "week {w}");
        assert!(keys[1].date.since(keys[0].date) >= 2);
    }
    // The recovery week keeps one, short.
    let keys: Vec<_> = r.week(mon.shift(21)).into_iter().filter(|s| s.role == Role::Key).collect();
    assert_eq!(keys.len(), 1);
    assert!(keys[0].duration_min <= 60);
}

#[test]
fn skipped_days_stay_free_and_manual_sessions_stay() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let s = r.week(mon)[0].clone();
    r.set(&s.id, |s| s.skipped = true);
    let wed = mon.shift(2);
    r.sessions.push(group_ride("g".into(), 1, wed, "Club".into(), 180, GroupFeel::Hard));
    r.go(mon);
    assert!(r.on(s.date).is_none());
    assert_eq!(r.on(wed).unwrap().id, "g");
    r.hard_days_apart(mon, mon);
}

#[test]
fn two_devices_make_the_same_plan() {
    let mon = d(MON);
    let mut a = Run::plan8();
    let mut b = Run::plan8();
    let off = Availability { date: mon.shift(5), updated_at: 1, deleted: false, slot: slot(0) };
    for r in [&mut a, &mut b] {
        r.overrides.push(off.clone());
        r.go(mon);
    }
    assert_eq!(a.sessions, b.sessions);
}

fn race(date: &str, name: &str, kind: EventKind, priority: Priority) -> PlanEvent {
    PlanEvent { date: d(date), name: Some(name.into()), kind, priority }
}

/// 16 weeks: a crit (C), a climb (A), then a time trial (B); in no order.
fn races() -> PlanRequest {
    let events = vec![
        race("2027-03-14", "TT", EventKind::TimeTrial, Priority::B),
        race("2027-01-17", "Crit", EventKind::Crit, Priority::C),
        race("2027-02-21", "Climb", EventKind::Climb, Priority::A),
    ];
    PlanRequest {
        events,
        ..req(PlanLength::Event { date: d("2027-03-14"), name: None }, grid5())
    }
}

#[test]
fn several_races_fresh_for_each_and_focused_on_the_main_one() {
    let r = races();
    let mut i = input(r.clone());
    i.with_workouts = true;
    let p = generate(&i).unwrap();
    assert_eq!(p.name, "Climb + 2 races");
    assert_eq!(p.weeks.len(), 16);
    for e in r.targets() {
        let day = |k: i32| p.sessions.iter().find(|s| s.date == e.date.shift(k));
        assert_eq!(day(0).unwrap().kind, SessionKind::Event);
        assert_eq!(day(0).unwrap().title, e.title());
        let easy = e.priority.window().1;
        for k in 1..=easy {
            assert!(day(-k).is_none_or(|s| !s.is_hard()), "{} −{k}: {:?}", e.title(), day(-k));
        }
        assert!(day(1).is_none_or(|s| !s.is_hard()), "{} +1", e.title());
        assert!(
            (1..=2).any(|k| day(-k).is_some_and(|s| matches!(s.kind, SessionKind::Workout { workout_kind: K::Openers }))),
            "{}: openers",
            e.title()
        );
    }
    let keys = |name: &str| p.sessions.iter().filter(|s| s.role == Role::Key && s.for_event.as_deref() == Some(name)).count();
    let (crit, climb, tt) = (keys("Crit"), keys("Climb"), keys("TT"));
    assert!(crit >= 1 && tt >= 1, "every race is trained for: {crit} {climb} {tt}");
    assert!(climb > tt && climb > crit, "most for the main race: {crit} {climb} {tt}");
    let kinds = |name: &str| -> Vec<K> {
        p.sessions
            .iter()
            .filter(|s| s.role == Role::Key && s.for_event.as_deref() == Some(name))
            .filter_map(|s| match s.kind {
                SessionKind::Workout { workout_kind } => Some(workout_kind),
                _ => None,
            })
            .collect()
    };
    assert!(kinds("Crit").iter().all(|k| matches!(k, K::Anaerobic | K::Vo2max | K::Mixed)));
    assert!(kinds("TT").iter().all(|k| matches!(k, K::Tempo | K::SweetSpot | K::Threshold)));
    // The A race has the taper week; building starts again after it.
    let phase = |s: &str| p.weeks.iter().find(|w| w.start == d(s).week_start()).unwrap().phase;
    assert_eq!(phase("2027-02-21"), Phase::Taper);
    assert_eq!(phase("2027-03-14"), Phase::Taper);
    assert_ne!(phase("2027-01-17"), Phase::Taper);
}

#[test]
fn replanning_with_races_is_stable() {
    let mut r = Run::new(races());
    let mon = d(MON);
    r.go(mon);
    for k in [0, 20, 50, 80, 100] {
        let day = mon.shift(k);
        r.ride_all(mon, day);
        r.rides.dedup_by_key(|a| a.id.clone());
        r.go(day);
        let again = r.go(day);
        assert!(again.write.is_empty() && again.remove.is_empty(), "{day}: {again:?}");
        assert_eq!(r.plan.weeks.len(), 16);
        let n = r.sessions.iter().filter(|s| s.kind == SessionKind::Event).count();
        assert_eq!(n, 3, "{day}");
    }
}

#[test]
fn old_plans_and_sessions_load_and_old_moves_stay() {
    let mut r = Run::plan8();
    let mon = d(MON);
    let mut v = serde_json::to_value(&r.plan).unwrap();
    v["request"].as_object_mut().unwrap().remove("events");
    r.plan = serde_json::from_value(v).unwrap();
    // As stored before: no `askedTss`, no `pinned`; one was moved to Friday.
    let s0 = r.sessions[0].clone();
    for s in r.sessions.iter_mut() {
        s.asked_tss = None;
    }
    r.set(&s0.id, |s| s.date = mon.shift(4));
    r.go(mon);
    assert_eq!(r.on(mon.shift(4)).unwrap().id, s0.id);
    let again = r.go(mon);
    assert!(again.write.is_empty() && again.remove.is_empty());
}

#[test]
fn a_new_usual_week_starts_on_its_day() {
    let mut r = Run::plan8();
    let mon = d(MON);
    r.go(mon);
    let from = mon.shift(14);
    r.plan = with_grid(&r.plan, grid4(), None, from);
    r.go(mon);
    assert_eq!(r.plan.slot_on(mon.shift(2)), slot(75), "the old week until then");
    assert_eq!(r.plan.slot_on(from.shift(2)), slot(0));
    assert!(r.sessions.iter().filter(|s| s.date >= from).all(|s| s.date.weekday() != 2));
    assert!(r.sessions.iter().any(|s| s.date < from && s.date.weekday() == 2));
}

// ---------------------------------------------------------------------------
// Found by riding plans through (review of 2026-12-11)
// ---------------------------------------------------------------------------

fn usual95() -> Run {
    rider95([120, 105, 105, 105, 105, 150, 180])
}

/// Rides every session up to `to` as planned, replanning each day.
fn ride_through(r: &mut Run, from: Day, to: Day) {
    for k in from.0..to.0 {
        r.go(Day(k));
        r.ride_all(Day(k), Day(k + 1));
    }
    r.go(to);
}

fn session_if(s: &PlannedSession) -> f64 {
    (s.target_tss / 100.0 / (f64::from(s.duration_min) / 60.0)).sqrt()
}

#[test]
fn a_missed_key_never_grows_nor_inflates_the_week() {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    let w2 = mon.shift(7);
    ride_through(&mut r, mon, w2);
    let normal = r.plan.week_of(w2).unwrap().target_tss;
    let key = r.week(w2).iter().filter(|s| s.role == Role::Key).map(|s| s.target_tss).fold(0.0, f64::max);
    for k in 1..6 {
        let day = w2.shift(k);
        r.go(day);
        let shown = r.plan.week_of(w2).unwrap().target_tss;
        assert!(shown <= normal * 1.05, "{day}: week shows {shown}, was {normal}");
        let long = r.week(w2).iter().find(|s| s.role == Role::Long && s.date >= day).map(|s| s.date);
        for s in r.week(w2).iter().filter(|s| s.date >= day && s.role == Role::Key) {
            assert!(s.target_tss <= key * 1.08, "{day}: key of {} TSS, normally {key}", s.target_tss);
            assert!(long.is_none_or(|l| l.since(s.date) != 1), "{day}: key the day before the long ride");
        }
    }
}

#[test]
fn back_from_a_break_the_first_ride_is_easy() {
    let mon = d(MON);
    let mut r = usual95();
    ride_through(&mut r, mon, mon.shift(7));
    for k in 14..19 {
        let day = mon.shift(k);
        r.go(day);
        if let Some(s) = r.on(day) {
            assert_ne!(s.role, Role::Key, "{day}: {}", s.title);
        }
    }
}

#[test]
fn an_eased_key_does_not_come_back() {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    r.fatigue = Some("tired".into());
    let mut eased = 0;
    for k in 0..7 {
        let day = mon.shift(k);
        r.go(day);
        eased += r.on(day).is_some_and(|s| s.eased_from.is_some()) as u32;
        let s = r.on(day).cloned();
        if let Some(s) = s {
            let mut a = ride(&format!("r{day}"), day, Sport::Cycling, s.target_tss);
            a.session_id = Some(s.id);
            r.rides.push(a);
        }
    }
    // Two keys and at most the long ride.
    assert!(eased <= 3, "{eased} eased sessions in a week");
}

#[test]
fn riding_saturday_as_planned_keeps_sundays_long_ride() {
    let mon = d(MON);
    let mut r = usual95();
    let sat = mon.shift(5);
    ride_through(&mut r, mon, sat);
    assert_eq!(r.on(mon.shift(6)).map(|s| s.role), Some(Role::Long));
    let planned = r.on(sat).cloned().unwrap();
    r.rides.push(ride_of(&planned, 125.0));
    r.go(sat.shift(1));
    assert_eq!(r.on(mon.shift(6)).map(|s| s.role), Some(Role::Long));
}

#[test]
fn moving_a_key_leaves_the_others_kind_alone() {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    let w2 = mon.shift(7);
    let keys: Vec<PlannedSession> = r.week(w2).into_iter().filter(|s| s.role == Role::Key).cloned().collect();
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0].kind, keys[1].kind);
    r.sessions.retain(|s| s.date != keys[1].date.shift(1));
    r.set(&keys[1].id, |s| {
        s.date = s.date.shift(1);
        s.pinned = true;
    });
    r.go(mon);
    let first = r.week(w2).into_iter().find(|s| s.role == Role::Key && !s.pinned).unwrap();
    assert_eq!(first.kind, keys[0].kind);
}

#[test]
fn a_short_spin_is_not_the_key_session() {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    let w2 = mon.shift(7);
    ride_through(&mut r, mon, w2);
    let key = r.week(w2).into_iter().find(|s| s.role == Role::Key).unwrap().clone();
    ride_through(&mut r, w2, key.date);
    r.rides.push(Activity { workout_name: Some(key.title.clone()), ..ride("spin", key.date, Sport::Cycling, 15.0) });
    r.go(key.date.shift(1));
    // The key missed is the one made up.
    let left = r.week(w2).into_iter().find(|s| s.role == Role::Key && s.date > key.date).unwrap();
    assert_eq!(left.kind, key.kind);
}

#[test]
fn the_hardest_keys_are_in_peak_weeks_and_light_weeks_stay_light() {
    let mon = d(MON);
    for e in [Experience::OneToThree, Experience::ThreePlus] {
        let mut q = req(weeks(16), [120, 105, 105, 105, 105, 150, 180].map(slot));
        q.style = PlanStyle::Polarized;
        q.current_hours = Some(9.5);
        q.rest_days = Some(1);
        let mut i = input(q);
        i.profile.experience = e;
        i.with_workouts = true;
        let p = generate(&i).unwrap();
        for s in p.sessions.iter().filter(|s| s.role == Role::Key) {
            let w = &p.weeks[(s.date.since(mon) / 7) as usize];
            let max = match w.phase {
                // Short ones: a few intervals weigh more.
                Phase::Recovery | Phase::Taper => 0.85,
                Phase::Base => 0.85,
                _ => 0.88,
            };
            assert!(session_if(s) <= max, "{} {:?} {} IF {:.2}", s.date, w.phase, s.title, session_if(s));
        }
        for w in &p.weeks {
            let keys = p.sessions.iter().filter(|s| s.role == Role::Key && s.date.week_start() == w.start).count();
            assert!(keys <= 2, "{} {keys} keys", w.start);
        }
    }
}

#[test]
fn a_beginner_gets_an_easy_ride_and_no_vo2max_at_first() {
    let mut q = req(weeks(8), [60, 0, 60, 0, 60, 90, 90].map(slot));
    q.style = PlanStyle::Polarized;
    q.current_hours = Some(3.0);
    let mut i = input(q);
    i.profile.experience = Experience::None;
    i.profile.weekly_hours = 3.0;
    i.current = CurrentLoad::default();
    let p = generate(&i).unwrap();
    for w in p.weeks.iter().filter(|w| matches!(w.phase, Phase::Base | Phase::Build | Phase::Peak)) {
        let ss: Vec<_> = p.sessions.iter().filter(|s| s.date.week_start() == w.start).collect();
        let keys = ss.iter().filter(|s| s.role == Role::Key).count();
        assert!(keys <= 1, "{}: {keys} keys of {} rides", w.start, ss.len());
        if w.phase == Phase::Base {
            assert!(!ss.iter().any(|s| s.kind == SessionKind::Workout { workout_kind: K::Vo2max }));
        }
    }
}

#[test]
fn the_closing_ftp_test_is_rested_and_away_from_the_race() {
    let race = d(MON).shift(17 * 7 - 2); // a Saturday
    let mut q = req(PlanLength::Event { date: race, name: Some("Race".into()) }, [120, 105, 105, 105, 105, 150, 180].map(slot));
    q.ftp_tests = true;
    q.style = PlanStyle::Polarized;
    q.current_hours = Some(9.5);
    let p = generate(&input(q)).unwrap();
    let tests: Vec<&PlannedSession> = p.sessions.iter().filter(|s| s.kind == SessionKind::FtpTest).collect();
    assert_eq!(tests.len(), 2);
    let t = tests[1];
    assert!(race.since(t.date) >= 21, "{} days before the race", race.since(t.date));
    let eve = p.sessions.iter().find(|s| s.date == t.date.shift(-1));
    assert!(eve.is_none_or(|s| !s.is_hard()), "{eve:?}");
}

// ---------------------------------------------------------------------------
// Variety
// ---------------------------------------------------------------------------

/// [`rider95`] over 16 weeks, with VO2max and surges as weak spots.
fn varied(slots: [u32; 7]) -> Run {
    let mut q = req(weeks(16), slots.map(slot));
    q.goal = Goal::Crits;
    q.current_hours = Some(9.5);
    q.style = PlanStyle::Polarized;
    q.rest_days = Some(1);
    let mut i = input(q.clone());
    i.profile.goal = Goal::Crits;
    i.profile.experience = Experience::OneToThree;
    i.profile.weekly_hours = 9.5;
    i.profile.weak_spots = vec![WeakSpot::Vo2max, WeakSpot::Surges];
    i.with_workouts = true;
    let (plan, sessions) = store(&generate(&i).unwrap(), q);
    Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None }
}

const EVEN: [u32; 7] = [105, 105, 105, 105, 105, 105, 180];

fn loading(r: &Run) -> Vec<Day> {
    r.plan
        .weeks
        .iter()
        .filter(|w| matches!(w.phase, Phase::Base | Phase::Build | Phase::Peak))
        .map(|w| w.start)
        .collect()
}

fn key_days(r: &Run, monday: Day) -> Vec<u32> {
    r.week(monday).iter().filter(|s| s.role == Role::Key).map(|s| s.date.weekday()).collect()
}

fn formats(r: &Run, kind: K) -> Vec<String> {
    r.sessions
        .iter()
        .filter(|s| s.kind == SessionKind::Workout { workout_kind: kind })
        .filter_map(|s| s.format_id.clone())
        .collect()
}

#[test]
fn a_kind_never_gets_the_same_workout_twice_in_a_row() {
    let r = varied(EVEN);
    for k in [K::Vo2max, K::Threshold, K::Mixed, K::Anaerobic] {
        let f = formats(&r, k);
        assert!(f.windows(2).all(|w| w[0] != w[1]), "{k:?}: {f:?}");
    }
    let vo2 = formats(&r, K::Vo2max);
    let kinds: std::collections::BTreeSet<&String> = vo2.iter().collect();
    assert!(kinds.len() >= 3, "{vo2:?}");
    // The weak spot's own formats still come most.
    let own = vo2.iter().filter(|f| ["vo2-3030", "vo2-4020"].contains(&f.as_str())).count();
    assert!(own * 2 >= vo2.len(), "{vo2:?}");
}

#[test]
fn a_stored_plan_that_repeats_itself_is_varied_at_the_next_replan() {
    let mut r = varied(EVEN);
    let mon = d(MON);
    let (_, like) = {
        let s = r.sessions.iter().find(|s| s.format_id.as_deref() == Some("vo2-3030")).unwrap();
        ((), s.clone())
    };
    for s in r.sessions.iter_mut().filter(|s| s.kind == like.kind) {
        s.format_id = like.format_id.clone();
        s.workout = like.workout.clone();
        s.title = like.title.clone();
    }
    r.go(mon);
    let f = formats(&r, K::Vo2max);
    assert!(f.windows(2).all(|w| w[0] != w[1]), "{f:?}");
}

#[test]
fn the_workout_after_a_ridden_one_differs() {
    let mut r = varied(EVEN);
    let mon = d(MON);
    let vo2 = SessionKind::Workout { workout_kind: K::Vo2max };
    let ids: Vec<(String, Day)> =
        r.sessions.iter().filter(|s| s.kind == vo2).map(|s| (s.id.clone(), s.date)).collect();
    let next_format = r.sessions.iter().find(|s| s.id == ids[1].0).unwrap().format_id.clone();
    // The ridden one turns out to be the format planned for the next.
    r.set(&ids[0].0, |s| s.format_id = next_format.clone());
    r.ride_all(mon, ids[0].1.shift(1));
    r.go(ids[0].1.shift(1));
    let f = formats(&r, K::Vo2max);
    assert_eq!(Some(&f[0]), next_format.as_ref());
    assert!(f.windows(2).all(|w| w[0] != w[1]), "{f:?}");
}

#[test]
fn hard_days_and_rest_days_change_from_week_to_week() {
    let r = varied(EVEN);
    let load = loading(&r);
    let pairs: Vec<Vec<u32>> = load.iter().map(|w| key_days(&r, *w)).collect();
    let distinct: std::collections::BTreeSet<_> = pairs.iter().collect();
    assert!(distinct.len() >= 3, "{pairs:?}");
    let rests: std::collections::BTreeSet<u32> = load
        .iter()
        .flat_map(|w| (0..7).filter(|k| r.on(w.shift(*k)).is_none()).map(|k| k as u32).collect::<Vec<_>>())
        .collect();
    assert!(rests.len() >= 2, "{rests:?}");
    for w in &load {
        assert_eq!(r.week(*w).len(), 6, "{w}: six rides");
    }
    let light: std::collections::BTreeSet<Vec<u32>> = r
        .plan
        .weeks
        .iter()
        .filter(|w| w.phase == Phase::Recovery)
        .map(|w| key_days(&r, w.start))
        .collect();
    assert!(light.len() >= 2, "recovery weeks: {light:?}");
}

#[test]
fn days_with_clearly_more_time_keep_the_hard_sessions() {
    let r = varied([75, 120, 75, 120, 75, 75, 180]);
    for w in loading(&r) {
        assert_eq!(key_days(&r, w), vec![1, 3], "{w}");
    }
}

#[test]
fn the_kind_that_comes_first_changes() {
    let r = varied(EVEN);
    let first: Vec<SessionKind> = loading(&r)
        .iter()
        .filter_map(|w| r.week(*w).iter().find(|s| s.role == Role::Key).map(|s| s.kind.clone()))
        .collect();
    let vo2 = first.iter().filter(|k| **k == SessionKind::Workout { workout_kind: K::Vo2max }).count();
    assert!(vo2 >= 2 && first.len() - vo2 >= 2, "{first:?}");
}

#[test]
fn a_week_under_way_keeps_its_hard_days() {
    let mut r = varied(EVEN);
    let mon = d(MON);
    r.go(mon);
    for k in 0..84 {
        let day = mon.shift(k);
        let monday = day.week_start();
        r.go(day);
        let before = key_days(&r, monday);
        let kinds = |r: &Run| -> Vec<SessionKind> {
            r.week(monday).iter().filter(|s| s.role == Role::Key).map(|s| s.kind.clone()).collect()
        };
        let before_kinds = kinds(&r);
        r.ride_all(day, day.shift(1));
        r.go(day);
        let again = r.go(day);
        assert!(again.write.is_empty() && again.remove.is_empty(), "{day}: {again:?}");
        assert_eq!(key_days(&r, monday), before, "{day}");
        assert_eq!(kinds(&r), before_kinds, "{day}");
    }
}

/// Week 2 of a plan ridden as planned up to its first key, then `ride` on the key's day,
/// replanned that same day.
struct KeyDay {
    r: Run,
    key: PlannedSession,
    /// The week's keys after the key's day, and its target TSS, before the ride.
    later: Vec<(Day, SessionKind)>,
    week_tss: f64,
}

fn key_day_with(ride: impl FnOnce(&PlannedSession) -> Activity, pin: bool) -> KeyDay {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    let w2 = mon.shift(7);
    ride_through(&mut r, mon, w2);
    let key = r.week(w2).into_iter().find(|s| s.role == Role::Key).unwrap().clone();
    ride_through(&mut r, w2, key.date);
    if pin {
        r.set(&key.id, |s| s.pinned = true);
    }
    let later = later_keys(&r, &key);
    let week_tss = r.plan.week_of(w2).unwrap().target_tss;
    r.rides.push(ride(&key));
    r.go(key.date);
    KeyDay { r, key, later, week_tss }
}

impl KeyDay {
    fn later(&self) -> Vec<(Day, SessionKind)> {
        later_keys(&self.r, &self.key)
    }

    fn status(&self) -> SessionStatus {
        let st = session_states(&self.r.sessions, &self.r.rides, &BTreeMap::new(), 0, self.key.date);
        status_of(&st, &self.key.id).0
    }

    fn week_tss(&self) -> f64 {
        self.r.plan.week_of(self.key.date.week_start()).unwrap().target_tss
    }

    /// Replanning again the same day changes nothing.
    fn stable(&mut self) {
        let again = self.r.go(self.key.date);
        assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    }
}

/// The keys of `key`'s week after its day.
fn later_keys(r: &Run, key: &PlannedSession) -> Vec<(Day, SessionKind)> {
    let w = key.date.week_start();
    r.week(w).into_iter().filter(|s| s.role == Role::Key && s.date > key.date).map(|s| (s.date, s.kind.clone())).collect()
}

/// A ride of `h` hours at intensity factor `f`, with no workout name nor zones.
fn ride_at(key: &PlannedSession, h: f64, f: f64) -> Activity {
    let mut a = ride("group", key.date, Sport::Cycling, h * f * f * 100.0);
    a.moving_s = (h * 3600.0) as u32;
    a.intensity_factor = Some(f);
    a
}

#[test]
fn easy_group_ride_moves_todays_key() {
    let mut k = key_day_with(|k| ride_at(k, 2.0, 0.55), false);
    // Missed today, so not counted twice with its make-up.
    assert_eq!(k.status(), SessionStatus::Missed);
    assert!(k.later().iter().any(|(_, kind)| *kind == k.key.kind), "{:?}", k.later());
    // Made up, not added: the week holds no more than planned.
    assert!(k.week_tss() <= k.week_tss, "{} > {}", k.week_tss(), k.week_tss);
    k.stable();
}

#[test]
fn hard_ride_replaces_todays_key() {
    let mut k = key_day_with(|k| ride_at(k, 1.0, 0.90), false);
    assert_eq!(k.status(), SessionStatus::Missed);
    assert_eq!(k.later(), k.later);
    assert!(k.week_tss() <= k.week_tss, "{} > {}", k.week_tss(), k.week_tss);
    k.stable();
}

#[test]
fn matched_key_stays_done() {
    let mut k = key_day_with(|k| ride_of(k, k.target_tss), false);
    assert_eq!(k.status(), SessionStatus::Done);
    assert_eq!(k.later(), k.later);
    k.stable();
}

#[test]
fn a_pinned_key_ridden_easy_stays_and_is_not_made_up() {
    let mut k = key_day_with(|k| ride_at(k, 2.0, 0.55), true);
    assert_eq!(k.status(), SessionStatus::Today);
    assert_eq!(k.r.sessions.iter().find(|s| s.id == k.key.id).map(|s| s.date), Some(k.key.date));
    assert_eq!(k.later(), k.later);
    // The week keeps its load: within -15 % / +10 % of the planned target.
    let week = k.r.week(k.key.date.week_start());
    let planned: f64 = week.iter().map(|s| s.target_tss).sum();
    assert!((k.week_tss() - planned).abs() < 1.0, "target {} vs sessions {planned}", k.week_tss());
    assert!(k.week_tss() <= 1.10 * k.week_tss && k.week_tss() >= 0.85 * k.week_tss, "{} of {}", k.week_tss(), k.week_tss);
    // The easy days left keep a ride worth riding (no 10 min spin).
    for s in week.iter().filter(|s| s.role == Role::Easy && s.date > k.key.date) {
        assert!(s.duration_min >= 30, "{} {} min", s.date, s.duration_min);
    }
    k.stable();
}

/// Week after a short ride named as the key ("named") and a short easy ride
/// ("recorded"), optionally recorded from the key and refused by it.
fn key_day_refused(refused: bool) -> Vec<(Day, Role, SessionKind, u32)> {
    let mon = d(MON);
    let mut r = usual95();
    r.go(mon);
    let w2 = mon.shift(7);
    ride_through(&mut r, mon, w2);
    let key = r.week(w2).into_iter().find(|s| s.role == Role::Key).unwrap().clone();
    ride_through(&mut r, w2, key.date);
    let mut recorded = ride_at(&key, 0.4, 0.55);
    recorded.id = "recorded".into();
    let mut named = ride_at(&key, 0.3, 0.6);
    named.id = "named".into();
    named.workout_name = Some(key.title.clone());
    if refused {
        recorded.session_id = Some(key.id.clone());
        r.set(&key.id, |s| s.refused = vec!["recorded".into()]);
    }
    r.rides.extend([recorded, named]);
    r.go(key.date);
    let st = session_states(&r.sessions, &r.rides, &BTreeMap::new(), 0, key.date);
    assert_eq!(status_of(&st, &key.id), (SessionStatus::Done, Some("named".into())));
    r.week(w2).into_iter().map(|s| (s.date, s.role, s.kind.clone(), s.duration_min)).collect()
}

#[test]
fn a_refused_ride_is_no_link_for_replan() {
    // The key's day was short and unlinked: it is not held as a key day, refused link or not.
    assert_eq!(key_day_refused(true), key_day_refused(false));
}

/// A recovery week carries 60–70 % of the loading week before it, in about 80 % of its
/// time: Z2 rides rather than hour-long spins, one short key, one more rest day.
#[test]
fn recovery_weeks_keep_two_thirds_of_the_load() {
    for e in [Experience::UnderOne, Experience::OneToThree, Experience::ThreePlus] {
        for style in [PlanStyle::Polarized, PlanStyle::SweetSpot] {
            let mut q = req(weeks(16), [120, 105, 105, 105, 105, 150, 180].map(slot));
            q.style = style;
            q.current_hours = Some(9.5);
            q.rest_days = Some(1);
            let mut i = input(q);
            i.profile.experience = e;
            // Fit for the hours stated: the form floor doesn't hold the loading weeks back.
            (i.current.ctl, i.current.atl) = (70.0, 70.0);
            let p = generate(&i).unwrap();
            let ctx = format!("{e:?} {style:?}");
            let mut seen = 0;
            for (k, w) in p.weeks.iter().enumerate().filter(|(_, w)| w.phase == Phase::Recovery) {
                let before = &p.weeks[k - 1];
                let ratio = w.target_tss / before.target_tss;
                assert!((0.60..=0.70).contains(&ratio), "{ctx} w{}: {:.0} vs {:.0}", w.index, w.target_tss, before.target_tss);
                let time = f64::from(w.target_min) / f64::from(before.target_min);
                assert!((0.70..=0.90).contains(&time), "{ctx} w{}: {} vs {} min", w.index, w.target_min, before.target_min);
                let ss: Vec<_> = p.sessions.iter().filter(|s| s.date.week_start() == w.start).collect();
                let rides_before = p.sessions.iter().filter(|s| s.date.week_start() == before.start).count();
                assert!(ss.len() < rides_before, "{ctx} w{}: one more rest day", w.index);
                assert!(ss.iter().filter(|s| s.role == Role::Key).all(|s| s.duration_min <= 60), "{ctx}");
                for s in ss.iter().filter(|s| s.role == Role::Easy) {
                    assert_eq!(s.kind, SessionKind::Workout { workout_kind: K::Endurance }, "{ctx}");
                    assert!(s.duration_min >= 75, "{ctx} {} {} min", s.date, s.duration_min);
                    assert!(session_tss_if(s) <= 0.72, "{ctx} {} IF {:.2}", s.date, session_tss_if(s));
                }
                seen += 1;
            }
            assert!(seen >= 2, "{ctx}");
        }
    }
}

fn session_tss_if(s: &PlannedSession) -> f64 {
    (s.target_tss / (f64::from(s.duration_min) / 60.0) / 100.0).sqrt()
}

/// Short slots every day: the recovery week stays at 60–70 % of the week ridden before it,
/// and its long ride is never shorter than its easy rides.
#[test]
fn recovery_weeks_stay_light_on_short_slots() {
    for (grid, e) in [
        ([60u32; 7], Experience::ThreePlus),
        ([60u32; 7], Experience::OneToThree),
        ([120u32; 7], Experience::ThreePlus),
        ([75, 60, 60, 60, 60, 120, 150], Experience::UnderOne),
    ] {
        let mut i = input(req(weeks(12), grid.map(slot)));
        i.profile.experience = e;
        let p = generate(&i).unwrap();
        for (k, w) in p.weeks.iter().enumerate().filter(|(k, w)| *k > 0 && w.phase == Phase::Recovery) {
            let before = &p.weeks[k - 1];
            let ratio = w.target_tss / before.target_tss;
            assert!(ratio <= 0.705, "{grid:?} {e:?} w{}: {:.2} vs {:.2}", w.index, w.target_tss, before.target_tss);
            let ss: Vec<_> = p.sessions.iter().filter(|s| s.date.week_start() == w.start).collect();
            if let Some(long) = ss.iter().find(|s| s.role == Role::Long) {
                for s in ss.iter().filter(|s| s.role == Role::Easy) {
                    assert!(s.duration_min <= long.duration_min, "{grid:?} {e:?} w{}: easy {} > long {}", w.index, s.duration_min, long.duration_min);
                }
            }
        }
    }
}

/// The week after a main race is a recovery week; its first days after the race stay
/// recovery spins (D-61), not Z2 rides.
#[test]
fn days_after_a_race_stay_spins_in_a_recovery_week() {
    let mut q = races();
    q.grid = [120, 105, 105, 105, 105, 150, 180].map(slot);
    q.rest_days = Some(1);
    let mut i = input(q.clone());
    i.profile.experience = Experience::ThreePlus;
    let p = generate(&i).unwrap();
    let main = q.events.iter().find(|e| e.priority == Priority::A).unwrap();
    let after = main.priority.window().2;
    let week = p.weeks.iter().find(|w| w.start == main.date.shift(1).week_start()).unwrap();
    assert_eq!(week.phase, Phase::Recovery);
    for k in 1..=after {
        if let Some(s) = p.sessions.iter().find(|s| s.date == main.date.shift(k)) {
            assert_eq!(s.role, Role::Recovery, "+{k}: {}", s.title);
            assert!(s.duration_min <= 60, "+{k}: {} min", s.duration_min);
        }
    }
}

// ---------------------------------------------------------------------------
// Weekly load from projected form (D-53)
// ---------------------------------------------------------------------------

/// Tuesday to Sunday, long on Sunday: six ride days, about 12 h.
fn grid6() -> [DaySlot; 7] {
    [0, 105, 105, 105, 105, 150, 180].map(slot)
}

/// A rider like the app's: CTL 55, ATL 64 (a little tired), 500 TSS a week lately.
fn tired_rider(best: f64, n: u32) -> GenInput {
    let mut q = req(weeks(n), grid6());
    q.style = PlanStyle::Polarized;
    q.rest_days = Some(1);
    let mut i = input(q);
    i.profile.weekly_hours = 9.5;
    i.current = CurrentLoad {
        ctl: 55.0,
        atl: 64.0,
        weekly_tss: Some(500.0),
        weekly_hours: Some(9.0),
        best_weekly_tss: Some(best),
    };
    i
}

/// Fitness the day before the plan (CurrentLoad at `start − 1`).
fn start_fitness(i: &GenInput) -> Fitness {
    Fitness { date: i.request.start.shift(-1), ctl: i.current.ctl, atl: i.current.atl, ..Default::default() }
}

/// Daily fitness over the plan's weeks, from `start`, with the sessions' TSS.
fn plan_fitness(p: &PlanDraft, start: Fitness) -> Vec<Fitness> {
    let last = p.weeks.last().unwrap().start.shift(6);
    let loads: Vec<f64> = (start.date.0 + 1..=last.0)
        .map(|d| p.sessions.iter().filter(|s| s.date == Day(d)).map(|s| s.target_tss).sum())
        .collect();
    projection::run(start, &loads)
}

/// Form % going into each day: the day's TSB over the CTL of the day before.
fn going_in(series: &[Fitness], start: Fitness) -> Vec<(Day, f64)> {
    let mut prev = start.ctl;
    series
        .iter()
        .map(|f| {
            let out = (f.date, form_pct(f.tsb, prev));
            prev = f.ctl;
            out
        })
        .collect()
}

fn is_loading(p: Phase) -> bool {
    matches!(p, Phase::Base | Phase::Build | Phase::Peak)
}

#[test]
fn projection_step_and_run() {
    let f = Fitness { date: d(MON), ctl: 50.0, atl: 60.0, ..Default::default() };
    let n = projection::step(f, 70.0);
    assert_eq!(n.date, d(MON).shift(1));
    assert_eq!(n.load, 70.0);
    assert!((n.tsb - (-10.0)).abs() < 1e-9);
    let series = fitness_series(&[DayLoad { date: d(MON).shift(1), load: 70.0, ..Default::default() }], 50.0, 60.0);
    assert!((n.ctl - series[0].ctl).abs() < 1e-9 && (n.atl - series[0].atl).abs() < 1e-9);
    let r = projection::run(f, &[70.0, 0.0, 30.0]);
    assert_eq!(r.len(), 3);
    assert_eq!(r[0], n);
    assert_eq!(r[2].date, d(MON).shift(3));
}

#[test]
fn load_keeps_form_above_floor() {
    let i = tired_rider(550.0, 12);
    let p = generate(&i).unwrap();
    let start = start_fitness(&i);
    let form = going_in(&plan_fitness(&p, start), start);
    for w in p.weeks.iter().filter(|w| is_loading(w.phase)) {
        for (day, pct) in form.iter().filter(|(day, _)| day.week_start() == w.start) {
            assert!(*pct >= -30.5, "{day} ({:?}): {pct:.1} %", w.phase);
        }
    }
    // The floor lowers the first weeks, it doesn't empty them.
    assert!(p.weeks[0].target_tss > 300.0, "{:?}", p.weeks[0]);
}

#[test]
fn ramp_cap_holds() {
    // Big weeks lately (back from a break): CTL lags behind.
    let mut i = tired_rider(1200.0, 12);
    i.current.weekly_tss = Some(650.0);
    let p = generate(&i).unwrap();
    let start = start_fitness(&i);
    let series = plan_fitness(&p, start);
    let ctl_at = |day: Day| if day == start.date { start.ctl } else { series.iter().find(|f| f.date == day).unwrap().ctl };
    for w in p.weeks.iter().filter(|w| is_loading(w.phase)) {
        let rise = ctl_at(w.start.shift(6)) - ctl_at(w.start.shift(-1));
        assert!(rise <= 5.05, "{}: CTL +{rise:.2}", w.start);
    }
}

#[test]
fn no_history_still_generates() {
    let mut i = input(req(weeks(12), grid6()));
    i.current = CurrentLoad::default();
    let p = generate(&i).unwrap();
    let t: Vec<f64> = p.weeks.iter().filter(|w| is_loading(w.phase)).map(|w| w.target_tss).collect();
    assert!(t.iter().all(|x| *x > 0.0), "{t:?}");
    for w in t.windows(2) {
        assert!(w[1] <= 1.10 * w[0] + 1.0, "{t:?}");
    }
    // It still grows.
    assert!(t.last().unwrap() > &(1.1 * t[0]), "{t:?}");
}

#[test]
fn ceiling_grows_through_intensity() {
    // Fit and fresh, close to the ceiling (700): the first block reaches the hours cap.
    let mut i = tired_rider(560.0, 16);
    i.profile.experience = Experience::ThreePlus;
    i.current.ctl = 80.0;
    i.current.atl = 75.0;
    i.current.weekly_tss = Some(560.0);
    let p = generate(&i).unwrap();
    // Loading blocks: runs of loading weeks.
    let mut blocks: Vec<Vec<&PlanWeek>> = Vec::new();
    let mut open = false;
    for w in &p.weeks {
        if is_loading(w.phase) {
            if !open {
                blocks.push(Vec::new());
            }
            blocks.last_mut().unwrap().push(w);
        }
        open = is_loading(w.phase);
    }
    assert!(blocks.len() >= 3, "{:?}", phases_of(&p));
    let mean = |b: &[&PlanWeek], f: &dyn Fn(&PlanWeek) -> f64| b.iter().map(|w| f(w)).sum::<f64>() / b.len() as f64;
    let (first, last) = (&blocks[0], blocks.last().unwrap());
    let tss = |w: &PlanWeek| w.target_tss;
    let min = |w: &PlanWeek| f64::from(w.target_min);
    assert!(mean(last, &tss) > 1.05 * mean(first, &tss), "{:?}", p.weeks);
    // Weekly time stays within the first block's: past the hours cap the load grows through
    // intensity (keys and the long ride's late efforts). The first block's last week is
    // where the hours cap is reached.
    let top = first.last().unwrap();
    assert!(mean(last, &tss) >= 0.99 * top.target_tss, "{:?}", p.weeks);
    assert!(mean(last, &min) <= mean(first, &min) + 30.0, "{:?} vs {:?}", mean(last, &min), mean(first, &min));
    for s in p.sessions.iter().filter(|s| s.role == Role::Easy) {
        let h = f64::from(s.duration_min) / 60.0;
        let f = (s.target_tss / (h * 100.0)).sqrt();
        assert!(f <= 0.75 + 1e-6, "{} easy at IF {f:.3}", s.date);
    }
}

/// Real fitness carries what was ridden (D-53): a loading week ridden at half leaves the
/// rider fresher, so the next week still takes its step (never more than 10 % over the
/// light week's target), and the lower CTL then holds the weeks after it back.
#[test]
fn ridden_week_steers_next() {
    let mon = d(MON);
    let week2 = mon.shift(7);
    let plan_after = |share: f64| {
        let i = tired_rider(1200.0, 8);
        let q = i.request.clone();
        let (plan, sessions) = store(&generate(&i).unwrap(), q);
        let rides: Vec<Activity> = sessions
            .iter()
            .filter(|s| s.date < week2)
            .map(|s| ride(&format!("r{}", s.date), s.date, Sport::Cycling, s.target_tss * share))
            .collect();
        let r = replan(&ReplanInput {
            plan: &plan,
            sessions: &sessions,
            activities: &rides,
            library: &BTreeMap::new(),
            overrides: &[],
            tz_offset_min: 0,
            today: week2,
            profile: i.profile.clone(),
            rider: i.rider.clone(),
            current: i.current.clone(),
            fitness: None,
            fatigue: None,
            recent_zones: None,
            with_workouts: false,
        })
        .unwrap();
        assert!(is_loading(r.plan.weeks[0].phase) && is_loading(r.plan.weeks[1].phase));
        r.plan.weeks.iter().map(|w| w.target_tss).collect::<Vec<f64>>()
    };
    let (half, full) = (plan_after(0.5), plan_after(1.0));
    assert!(half[1] <= 1.1 * half[0] + 1.0, "{half:?}");
    let later = |v: &[f64]| v[2..].iter().sum::<f64>();
    assert!(later(&half) < later(&full), "half {half:?}, full {full:?}");
}

/// A week under way keeps the load target it had when it began, however it is ridden.
#[test]
fn a_week_under_way_keeps_its_load_target() {
    let mon = d(MON);
    let mut i = tired_rider(550.0, 8);
    i.with_workouts = true;
    let (plan, sessions) = store(&generate(&i).unwrap(), i.request.clone());
    let mut r = Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None };
    r.go(mon);
    let asked = r.plan.weeks[0].asked_tss.unwrap();
    for s in r.sessions.clone().iter().filter(|s| s.date < mon.shift(2)) {
        r.rides.push(ride_of(s, 1.5 * s.target_tss));
    }
    for k in 2..7 {
        r.go(mon.shift(k));
        assert_eq!(r.plan.weeks[0].asked_tss, Some(asked), "day {k}");
    }
}

/// A plan stored before weeks kept their asked load: the week under way keeps its stored
/// target and its sessions on the day the app is updated.
#[test]
fn a_week_under_way_without_asked_load_keeps_its_target() {
    let mut r = run16(None);
    let mon = d(MON);
    r.go(mon);
    let wed = mon.shift(2);
    r.ride_all(mon, wed);
    for w in &mut r.plan.weeks {
        w.asked_tss = None;
    }
    r.plan.anchor = None;
    let target = r.plan.weeks[0].target_tss;
    let again = r.go(wed);
    let rewritten: Vec<_> = again.write.iter().filter(|s| s.date < mon.shift(7)).map(|s| (s.date, s.target_tss)).collect();
    assert!(rewritten.is_empty(), "{rewritten:?}");
    assert!((r.plan.weeks[0].target_tss - target).abs() < 0.5, "{} vs {target}", r.plan.weeks[0].target_tss);
}

/// A rider with a little real history (CTL under 20): Form % counts CTL as 20, the plan
/// still loads and grows, and the floor about holds.
#[test]
fn low_ctl_uses_twenty_for_form() {
    let mut i = input(req(weeks(12), grid6()));
    i.current = CurrentLoad { ctl: 10.0, atl: 12.0, weekly_tss: Some(70.0), weekly_hours: Some(1.5), best_weekly_tss: None };
    let p = generate(&i).unwrap();
    let t: Vec<f64> = p.weeks.iter().filter(|w| is_loading(w.phase)).map(|w| w.target_tss).collect();
    assert!(t.iter().all(|x| *x > 0.0), "{t:?}");
    for w in t.windows(2) {
        assert!(w[1] <= 1.10 * w[0] + 1.0, "{t:?}");
    }
    // It grows by the normal step until the floor (TSB ≥ −6 at CTL 20) holds it.
    assert!(t.iter().copied().fold(0.0, f64::max) > 1.15 * t[0], "{t:?}");
    let start = start_fitness(&i);
    let form = going_in(&plan_fitness(&p, start), start);
    for w in p.weeks.iter().filter(|w| is_loading(w.phase)) {
        for (day, pct) in form.iter().filter(|(day, _)| day.week_start() == w.start) {
            // A key is never under an hour: at CTL under 20 (TSB ≥ −6 for the floor) one
            // can miss it by a few points, still clear of the tired check.
            assert!(*pct >= -33.0, "{day}: {pct:.1} %");
        }
    }
}

/// A week ridden as planned on Monday: Tuesday's replan rewrites none of its sessions.
#[test]
fn monday_ridden_as_planned_changes_nothing_on_tuesday() {
    let mon = d(MON);
    let mut i = tired_rider(550.0, 8);
    i.with_workouts = true;
    let (plan, sessions) = store(&generate(&i).unwrap(), i.request.clone());
    let mut r = Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None };
    r.go(mon);
    r.go(mon);
    r.ride_all(mon, mon.shift(1));
    let again = r.go(mon.shift(1));
    let sunday = mon.shift(6);
    let rewritten: Vec<_> = again.write.iter().filter(|w| w.date <= sunday).map(|w| (w.date, w.target_tss)).collect();
    assert!(rewritten.is_empty(), "{rewritten:?}");
}

// ---------------------------------------------------------------------------
// Recovery weeks placed by the projection (D-35, D-53)
// ---------------------------------------------------------------------------

/// A rider like the app's over 16 weeks (or up to `race`): 9.5 h, two years in, fit for it.
fn run16(race: Option<Day>) -> Run {
    let length = race.map_or(weeks(16), |date| PlanLength::Event { date, name: Some("Race".into()) });
    let mut q = req(length, [120, 105, 105, 105, 105, 150, 180].map(slot));
    q.current_hours = Some(9.5);
    q.style = PlanStyle::Polarized;
    q.rest_days = Some(1);
    let mut i = input(q.clone());
    i.profile.experience = Experience::OneToThree;
    i.profile.weekly_hours = 9.5;
    (i.current.ctl, i.current.atl) = (70.0, 70.0);
    i.with_workouts = true;
    let (plan, sessions) = store(&generate(&i).unwrap(), q);
    Run { plan, sessions, rides: Vec::new(), overrides: Vec::new(), fatigue: None, profile: i.profile, current: i.current, fitness: None }
}

/// Lengths of the runs of loading weeks.
fn blocks(phases: &[Phase]) -> Vec<usize> {
    phases.split(|p| !is_loading(*p)).map(<[Phase]>::len).filter(|n| *n > 0).collect()
}

/// The stored plan's phases set to `loading` loading weeks, then a recovery week, then
/// what it had; the anchor frozen on week `current` (1-based) with that plan and Form %
/// `projected` every day.
fn anchored(r: &mut Run, loading: usize, current: usize, projected: f64) {
    for (k, w) in r.plan.weeks.iter_mut().enumerate() {
        if k < loading {
            w.phase = if k < 2 { Phase::Base } else { Phase::Build };
        } else if k == loading {
            w.phase = Phase::Recovery;
        }
    }
    r.plan.anchor = Some(PlanAnchor {
        week_start: r.plan.weeks[current - 1].start,
        phases: r.plan.weeks.iter().map(|w| w.phase).collect(),
        form_pct: [projected; 7],
        tired: false,
        fresh: false,
        light: false,
    });
}

/// The Dashboard's fitness on `day` with Form % going into it about `pct` (CTL ≈ 60).
fn fitness_at(day: Day, pct: f64) -> Fitness {
    let ctl = 60.0;
    Fitness { date: day, load: 0.0, ctl, atl: ctl - pct / 100.0 * ctl, tsb: pct / 100.0 * ctl }
}

/// Wednesday of week `w` (1-based), the weeks before it ridden as planned.
fn ridden_to(r: &mut Run, w: usize) -> Day {
    let day = r.plan.weeks[w - 1].start.shift(2);
    r.ride_all(d(MON), day);
    day
}

#[test]
fn recovery_after_three_to_five() {
    let mut r = run16(None);
    let mon = d(MON);
    for k in 0..16 * 7 {
        let day = mon.shift(k);
        r.go(day);
        if let Some(s) = r.on(day).cloned() {
            r.rides.push(ride_of(&s, s.target_tss));
        }
    }
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    let b = blocks(&ph);
    assert!(b.iter().all(|n| (3..=5).contains(n)), "{ph:?}");
    assert_eq!(ph.last(), Some(&Phase::Recovery));
}

#[test]
fn tired_brings_recovery_forward() {
    let mut r = run16(None);
    anchored(&mut r, 5, 4, 0.0);
    let today = ridden_to(&mut r, 4);
    r.fitness = Some(fitness_at(today, -20.0));
    r.go(today);
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(is_loading(ph[3]), "{ph:?}");
    assert_eq!(ph[4], Phase::Recovery, "{ph:?}");
}

#[test]
fn fresh_delays_recovery() {
    let mut r = run16(None);
    anchored(&mut r, 4, 4, -20.0);
    let today = ridden_to(&mut r, 4);
    r.fitness = Some(fitness_at(today, 0.0));
    r.go(today);
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(is_loading(ph[4]), "{ph:?}");
    assert_eq!(ph[5], Phase::Recovery, "{ph:?}");
}

/// Once tired fires during a week, it holds until the week ends: back near the projection
/// the next morning, next week stays a recovery week and is laid out exactly as when the
/// gap still says tired (the same fitness, so only the flag differs).
#[test]
fn tired_stays_set_for_the_week() {
    let mut r = run16(None);
    anchored(&mut r, 5, 4, 0.0);
    let wed = ridden_to(&mut r, 4);
    r.fitness = Some(fitness_at(wed, -20.0));
    r.go(wed);
    assert_eq!(r.plan.weeks[4].phase, Phase::Recovery);
    let thu = wed.shift(1);
    r.ride_all(wed, thu);
    r.fitness = Some(fitness_at(thu, -2.0));
    // Control: the same morning with the projection 20 points above, so the gap fires.
    let mut still = Run { plan: r.plan.clone(), sessions: r.sessions.clone(), rides: r.rides.clone(), ..run16(None) };
    still.fitness = r.fitness;
    if let Some(a) = still.plan.anchor.as_mut() {
        a.form_pct[thu.weekday() as usize] = 18.0;
        a.tired = false;
    }
    let want = still.go(thu);
    let again = r.go(thu);
    assert_eq!(r.plan.weeks[4].phase, Phase::Recovery);
    assert_eq!(still.plan.weeks[4].phase, Phase::Recovery);
    let next = r.plan.weeks[4].start;
    let of = |x: &Replan| -> Vec<(Day, f64, u32)> {
        x.write.iter().filter(|w| w.date >= next).map(|w| (w.date, w.target_tss, w.duration_min)).collect()
    };
    assert_eq!(of(&again), of(&want));
}

#[test]
fn max_block_forces_recovery() {
    let mut r = run16(None);
    anchored(&mut r, 5, 5, -20.0);
    let today = ridden_to(&mut r, 5);
    r.fitness = Some(fitness_at(today, 0.0));
    r.go(today);
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(ph[..5].iter().all(|p| is_loading(*p)), "{ph:?}");
    assert_eq!(ph[5], Phase::Recovery, "{ph:?}");
}

/// Week 4 of a block ridden Monday to Saturday at `share` of its sessions, replanned on its
/// Sunday; the anchor has week 5 recover.
fn light_week_four(share: f64) -> Run {
    let mut r = run16(None);
    anchored(&mut r, 4, 4, 0.0);
    let mon = r.plan.weeks[3].start;
    r.ride_all(d(MON), mon);
    let sun = mon.shift(6);
    let week: Vec<PlannedSession> = r.sessions.iter().filter(|s| s.date >= mon && s.date < sun && !s.skipped).cloned().collect();
    if share > 0.0 {
        r.rides.extend(week.iter().map(|s| ride_of(s, share * s.target_tss)));
    }
    r.go(sun);
    r
}

/// A loading week ridden at 65 % of its asked load or less, once the block has its
/// minimum, is the block's recovery week (D-53): the next one loads.
#[test]
fn a_missed_week_counts_as_recovery() {
    let r = light_week_four(0.0);
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(is_loading(ph[3]), "{ph:?}");
    assert!(is_loading(ph[4]), "{ph:?}");
    // At 80 % it is a loading week: the recovery week stays.
    let r = light_week_four(0.8);
    assert_eq!(r.plan.weeks[4].phase, Phase::Recovery);
}

/// Once the current week counts as light, it holds for the week (D-53): a big extra ride on
/// its Saturday does not turn next week back into a recovery week.
#[test]
fn a_light_week_stays_light_for_the_week() {
    let mut r = run16(None);
    anchored(&mut r, 4, 4, 0.0);
    let mon = r.plan.weeks[3].start;
    r.ride_all(d(MON), mon);
    let sat = mon.shift(5);
    r.go(sat);
    assert!(r.plan.anchor.as_ref().is_some_and(|a| a.light));
    assert!(is_loading(r.plan.weeks[4].phase));
    let asked = r.plan.weeks[3].asked_tss.unwrap_or(r.plan.weeks[3].target_tss);
    r.rides.push(ride(&format!("extra{sat}"), sat, Sport::Cycling, asked));
    r.go(mon.shift(6));
    assert!(is_loading(r.plan.weeks[4].phase), "{:?}", r.plan.weeks.iter().map(|w| w.phase).collect::<Vec<_>>());
}

/// Once past, a missed week restarts the block: five loading weeks around it do not force
/// a recovery week.
#[test]
fn a_past_missed_week_restarts_the_block() {
    let mut r = run16(None);
    anchored(&mut r, 7, 5, 0.0);
    let missed = r.plan.weeks[3].start;
    r.ride_all(d(MON), missed);
    let wed = r.plan.weeks[4].start.shift(2);
    r.ride_all(missed.shift(7), wed);
    r.go(wed);
    let ph: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(ph[..7].iter().all(|p| is_loading(*p)), "{ph:?}");
}

/// Review focus 3: very tired mid-week, the current week stays what it was.
#[test]
fn current_week_keeps_type() {
    let mut r = run16(None);
    anchored(&mut r, 5, 4, 0.0);
    let today = ridden_to(&mut r, 4);
    r.go(today);
    assert_eq!(r.plan.weeks[3].phase, Phase::Build);
    let before: Vec<PlannedSession> = r.week(r.plan.weeks[3].start).into_iter().filter(|s| s.date >= today).cloned().collect();
    r.fitness = Some(fitness_at(today, -40.0));
    let again = r.go(today);
    assert_eq!(r.plan.weeks[3].phase, Phase::Build);
    assert_eq!(r.plan.weeks[4].phase, Phase::Recovery);
    let sunday = r.plan.weeks[3].start.shift(6);
    let rewritten: Vec<_> = again.write.iter().filter(|w| w.date >= today && w.date <= sunday).map(|w| (w.date, w.title.clone())).collect();
    assert!(rewritten.is_empty(), "{rewritten:?}");
    let after: Vec<PlannedSession> = r.week(r.plan.weeks[3].start).into_iter().filter(|s| s.date >= today).cloned().collect();
    assert_eq!(before, after);
}

/// Review focus 2: rerun the same day, and the next day without a ride: nothing changes.
#[test]
fn rerun_same_day_changes_nothing() {
    let mut r = run16(None);
    let mon = d(MON).shift(7);
    r.ride_all(d(MON), mon);
    r.go(mon);
    // The week's rest day.
    let rest = (0..7).map(|k| mon.shift(k)).find(|day| r.on(*day).is_none()).expect("a rest day");
    r.ride_all(mon, rest);
    r.go(rest);
    let phases: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    let anchor = r.plan.anchor.clone();
    assert!(anchor.as_ref().is_some_and(|a| a.week_start == mon), "{anchor:?}");
    let again = r.go(rest);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    let next = r.go(rest.shift(1));
    assert!(next.write.is_empty() && next.remove.is_empty(), "{next:?}");
    assert_eq!(r.plan.weeks.iter().map(|w| w.phase).collect::<Vec<_>>(), phases);
    assert_eq!(r.plan.anchor, anchor);

    // The same with the real fitness given (Form % as projected on the rest day).
    let mut r = run16(None);
    r.ride_all(d(MON), rest);
    let f = fitness_at(rest, -10.0);
    r.fitness = Some(f);
    r.go(rest);
    let phases: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    let again = r.go(rest);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    r.fitness = Some(projection::step(f, 0.0));
    let next = r.go(rest.shift(1));
    assert!(next.write.is_empty() && next.remove.is_empty(), "{next:?}");
    assert_eq!(r.plan.weeks.iter().map(|w| w.phase).collect::<Vec<_>>(), phases);
}

#[test]
fn closing_test_in_recovery_week() {
    let race = d(MON).shift(17 * 7 - 2);
    let mut q = req(PlanLength::Event { date: race, name: Some("Race".into()) }, [120, 105, 105, 105, 105, 150, 180].map(slot));
    q.ftp_tests = true;
    q.style = PlanStyle::Polarized;
    q.current_hours = Some(9.5);
    q.rest_days = Some(1);
    let mut i = input(q);
    i.profile.weekly_hours = 9.5;
    (i.current.ctl, i.current.atl) = (70.0, 70.0);
    let p = generate(&i).unwrap();
    let tests: Vec<&PlannedSession> = p.sessions.iter().filter(|s| s.kind == SessionKind::FtpTest).collect();
    assert_eq!(tests.len(), 2);
    let k = (tests[1].date.since(p.weeks[0].start) / 7) as usize;
    assert_eq!(p.weeks[k].phase, Phase::Recovery, "{:?}", phases_of(&p));
    assert!(k >= p.weeks.len() / 2, "week {}", k + 1);
    assert!(race.since(tests[1].date) >= 21);
    assert!(blocks(&phases_of(&p)).iter().all(|n| (3..=5).contains(n)), "{:?}", phases_of(&p));
}

/// Review focus 2 with the real fitness given: the first run of the week moves a recovery
/// week one week earlier; reruns the same day and the next day (no new ride) move nothing.
#[test]
fn a_moved_recovery_week_stays_moved_on_reruns() {
    let mut r = run16(None);
    // Stored: six loading weeks, recovery in week 7; the current week 4 stalls.
    anchored(&mut r, 6, 4, 0.0);
    r.plan.anchor = None;
    let asked = r.plan.weeks[2].asked_tss.unwrap();
    r.plan.weeks[3].asked_tss = Some(asked - 60.0);
    let tue = r.plan.weeks[3].start.shift(1);
    r.ride_all(d(MON), tue.shift(1));
    let f = fitness_at(tue, -15.0);
    r.fitness = Some(f);
    r.go(tue);
    let phases: Vec<Phase> = r.plan.weeks.iter().map(|w| w.phase).collect();
    assert!(phases[..5].iter().all(|p| is_loading(*p)), "{phases:?}");
    assert_eq!(phases[5], Phase::Recovery, "{phases:?}");
    let anchor = r.plan.anchor.clone().unwrap();
    assert_eq!(anchor.phases[6], Phase::Recovery, "the anchor keeps the stored phases");
    let again = r.go(tue);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    assert_eq!(r.plan.weeks.iter().map(|w| w.phase).collect::<Vec<_>>(), phases);
    // Wednesday morning, nothing ridden since: the fitness as projected.
    r.fitness = Some(projection::step(f, 0.0));
    let next = r.go(tue.shift(1));
    assert!(next.write.is_empty() && next.remove.is_empty(), "{next:?}");
    assert_eq!(r.plan.weeks.iter().map(|w| w.phase).collect::<Vec<_>>(), phases);
    assert_eq!(r.plan.anchor.as_ref(), Some(&anchor));
}

// ---------------------------------------------------------------------------
// Taper (D-61)
// ---------------------------------------------------------------------------

/// A race plan for the app's rider: every day free, 9.5 h, CTL 70, one race.
fn race_plan(date: Day, priority: Priority) -> GenInput {
    let mut q = req(PlanLength::Event { date, name: Some("Race".into()) }, [120, 105, 105, 105, 105, 150, 180].map(slot));
    q.style = PlanStyle::Polarized;
    q.goal = Goal::Crits;
    q.current_hours = Some(9.5);
    q.rest_days = Some(1);
    q.events = vec![race(&date.to_string(), "Race", EventKind::RoadRace, priority)];
    let mut i = input(q);
    i.profile.experience = Experience::OneToThree;
    i.profile.weekly_hours = 9.5;
    (i.current.ctl, i.current.atl) = (70.0, 70.0);
    i
}

/// Taper weeks before the race (the race week counts when the race is not its Monday),
/// and the days from the first one's Monday to the race.
fn taper_span(p: &PlanDraft, race: Day) -> (usize, i32) {
    let t: Vec<&PlanWeek> = p.weeks.iter().filter(|w| w.phase == Phase::Taper && w.start < race && race.since(w.start) < 28).collect();
    (t.len(), t.first().map_or(0, |w| race.since(w.start)))
}

#[test]
fn taper_length_by_priority() {
    use super::load::taper_weeks;
    let sat = d("2027-02-13");
    let mon = d("2027-02-15");
    let wed = d("2027-02-17");
    assert_eq!(taper_weeks(sat, Priority::A), 2);
    assert_eq!(taper_weeks(mon, Priority::A), 2);
    assert_eq!(taper_weeks(wed, Priority::A), 3);
    assert_eq!(taper_weeks(sat, Priority::B), 2);
    assert_eq!(taper_weeks(wed, Priority::B), 2);
    assert_eq!(taper_weeks(sat, Priority::C), 0);
    for (race, priority, want) in [
        (sat, Priority::A, (2, 12)),
        (mon, Priority::A, (2, 14)),
        (wed, Priority::A, (3, 16)),
        (sat, Priority::B, (2, 12)),
        (wed, Priority::B, (2, 9)),
    ] {
        let p = generate(&race_plan(race, priority)).unwrap();
        assert_eq!(taper_span(&p, race), want, "{race} {priority:?}: {:?}", phases_of(&p));
    }
    let p = generate(&race_plan(sat, Priority::C)).unwrap();
    assert!(p.weeks.iter().all(|w| w.phase != Phase::Taper), "{:?}", phases_of(&p));
}

#[test]
fn taper_reaches_race_form() {
    let race = d("2027-03-20");
    let i = race_plan(race, Priority::A);
    let p = generate(&i).unwrap();
    let start = start_fitness(&i);
    let form = going_in(&plan_fitness(&p, start), start);
    let pct = form.iter().find(|(day, _)| *day == race).unwrap().1;
    assert!((10.0..=25.0).contains(&pct), "race day {pct:.1} % {:?}", phases_of(&p));
    // Progressive: each taper week carries no more than the one before.
    let t: Vec<f64> = p.weeks.iter().filter(|w| w.phase == Phase::Taper).map(|w| w.asked_tss.unwrap()).collect();
    assert!(t.len() >= 2 && t.windows(2).all(|w| w[1] <= w[0] + 0.1), "{t:?}");
}

#[test]
fn taper_keeps_intensity() {
    let race = d("2027-03-20");
    let p = generate(&race_plan(race, Priority::A)).unwrap();
    let mut over = 0;
    for w in p.weeks.iter().filter(|w| w.phase == Phase::Taper) {
        let keys: Vec<&PlannedSession> = p
            .sessions
            .iter()
            .filter(|s| s.role == Role::Key && s.date.week_start() == w.start && race.since(s.date) > 3)
            .collect();
        assert!(!keys.is_empty(), "{}: no key", w.start);
        for s in keys {
            let top = 0.86 * (105.0 / f64::from(s.duration_min.max(105))).sqrt();
            assert!(session_if(s) <= top + 0.005, "{} IF {:.3}", s.date, session_if(s));
            over += usize::from(session_if(s) > 0.805);
        }
    }
    assert!(over >= 1, "taper keys stay at the peak's IF, not 0.80");
    // Nothing hard in the last three days.
    for s in p.sessions.iter().filter(|s| (1..=3).contains(&race.since(s.date))) {
        assert!(!s.is_hard(), "{} {:?}", s.date, s.role);
    }
}

#[test]
fn taper_keeps_frequency() {
    let race = d("2027-03-20");
    let p = generate(&race_plan(race, Priority::A)).unwrap();
    let rides = |w: &PlanWeek| p.sessions.iter().filter(|s| s.date.week_start() == w.start && s.role != Role::Event).count();
    let usual = p.weeks.iter().filter(|w| is_loading(w.phase)).map(rides).max().unwrap();
    for w in p.weeks.iter().filter(|w| w.phase == Phase::Taper) {
        // The race week ends with the race: its days before it count.
        let days = (0..7).filter(|k| w.start.shift(*k) < race).count();
        let least = (0.8 * usual as f64 * days as f64 / 7.0).ceil() as usize;
        assert!(rides(w) >= least, "{}: {} rides, usual {usual}", w.start, rides(w));
    }
    // A whole taper week: 80 % of the usual.
    assert!(rides(&p.weeks[p.weeks.len() - 2]) >= (0.8 * usual as f64).ceil() as usize);
}

/// Review focus 4: two main races four weeks apart.
#[test]
fn two_main_races_four_weeks_apart() {
    let (first, second) = (d("2027-02-13"), d("2027-03-13"));
    let mut i = race_plan(second, Priority::A);
    i.request.events = vec![
        race("2027-02-13", "One", EventKind::RoadRace, Priority::A),
        race("2027-03-13", "Two", EventKind::RoadRace, Priority::A),
    ];
    let p = generate(&i).unwrap();
    let phase = |day: Day| p.weeks.iter().find(|w| w.start == day.week_start()).unwrap().phase;
    for race in [first, second] {
        assert_eq!(taper_span(&p, race), (2, 12), "{race}: {:?}", phases_of(&p));
    }
    assert_eq!(phase(first.shift(7)), Phase::Recovery, "{:?}", phases_of(&p));
    // And it replans through both races.
    let mut r = Run::new(i.request.clone());
    for k in [0, 40, 75, 90, 100, 108] {
        let day = d(MON).shift(k);
        r.ride_all(d(MON), day);
        r.rides.dedup_by_key(|a| a.id.clone());
        r.go(day);
    }
    assert_eq!(r.plan.weeks.len(), p.weeks.len());
}

/// Form % going into each race day of `p`, ridden as planned.
fn race_forms(i: &GenInput, p: &PlanDraft) -> Vec<(Day, f64)> {
    let start = start_fitness(i);
    let form = going_in(&plan_fitness(p, start), start);
    i.request.targets().iter().map(|e| (e.date, form.iter().find(|(d, _)| *d == e.date).unwrap().1)).collect()
}

/// Two main races close together: each gets its own taper, aimed at its own race day.
#[test]
fn close_main_races_each_reach_race_form() {
    for (gap, priority) in [(14, Priority::A), (7, Priority::A), (14, Priority::B), (7, Priority::B)] {
        let (first, second) = (d("2027-02-13"), d("2027-02-13").shift(gap));
        let mut i = race_plan(second, priority);
        i.request.events = vec![
            race(&first.to_string(), "One", EventKind::RoadRace, priority),
            race(&second.to_string(), "Two", EventKind::RoadRace, priority),
        ];
        let p = generate(&i).unwrap();
        for (day, pct) in race_forms(&i, &p) {
            assert!(pct >= 10.0, "gap {gap}: {day} {pct:.1} % {:?}", phases_of(&p));
        }
    }
}

/// A plan ending on a minor race: no taper, and its last block keeps the block maximum.
#[test]
fn last_minor_race_keeps_the_block_maximum() {
    for weeks_after in 6..=12 {
        let main = d("2027-01-16");
        let minor = main.shift(7 * weeks_after);
        let mut i = race_plan(minor, Priority::A);
        i.request.events = vec![
            race(&main.to_string(), "Main", EventKind::RoadRace, Priority::A),
            race(&minor.to_string(), "Minor", EventKind::Crit, Priority::C),
        ];
        let p = generate(&i).unwrap();
        let ph = phases_of(&p);
        assert_ne!(*ph.last().unwrap(), Phase::Taper, "{ph:?}");
        // After the main race (the segment the minor race ends).
        let after = (main.since(p.weeks[0].start) / 7 + 1) as usize;
        assert!(blocks(&ph[after..]).iter().all(|n| *n <= 5), "{weeks_after}: {ph:?}");
    }
}

/// Six free weeks before a two-week taper: 3 loading + recovery + 2 loading, never a block
/// of six (the maximum is firm, the minimum gives one week before a taper).
#[test]
fn six_weeks_before_a_taper_recover_once() {
    let race = d("2027-01-16");
    let p = generate(&race_plan(race, Priority::A)).unwrap();
    let ph = phases_of(&p);
    assert_eq!(ph.len(), 8, "{ph:?}");
    assert!(blocks(&ph).iter().all(|n| *n <= 5), "{ph:?}");
    assert!(ph[..6].contains(&Phase::Recovery), "{ph:?}");
    assert_eq!(&ph[6..], &[Phase::Taper, Phase::Taper], "{ph:?}");
}

// Late efforts in the long ride (D-46, D-53)

fn long_formats(p: &PlanDraft) -> Vec<(Phase, String)> {
    let phase = |s: &PlannedSession| p.weeks.iter().find(|w| w.start == s.date.week_start()).unwrap().phase;
    p.sessions
        .iter()
        .filter(|s| s.role == Role::Long)
        .map(|s| (phase(s), s.format_id.clone().unwrap_or_default()))
        .collect()
}

#[test]
fn long_rides_carry_late_efforts_in_build_and_peak() {
    let mut i = race_plan(d("2027-03-20"), Priority::A);
    i.request.events[0].kind = EventKind::Crit;
    i.with_workouts = true;
    let p = generate(&i).unwrap();
    let longs = long_formats(&p);
    for ph in [Phase::Base, Phase::Build, Phase::Peak, Phase::Recovery] {
        assert!(longs.iter().any(|l| l.0 == ph), "no {ph:?} long ride: {longs:?}");
    }
    for (ph, f) in &longs {
        match ph {
            Phase::Build => assert_eq!(f, "end-late-ss"),
            Phase::Peak => assert_eq!(f, "end-late-thr"),
            _ => assert!(!f.starts_with("end-late"), "{ph:?} {f}"),
        }
    }
    // Still the long ride, not a key; its IF stays within a long ride's widened band.
    for s in p.sessions.iter().filter(|s| s.role == Role::Long && s.format_id.as_deref().is_some_and(|f| f.starts_with("end-late"))) {
        let w = s.workout.as_ref().unwrap();
        let hard = w.timeline().segments().iter().filter(|g| g.power_start.is_some_and(|p| p > 0.76)).count();
        assert!(hard >= 2, "{}", w.name);
        let f = (s.target_tss / (f64::from(s.duration_min) / 60.0 * 100.0)).sqrt();
        assert!(f <= 0.80 + 1e-6, "{}: IF {f:.3}", s.date);
    }
}

/// A steady race keeps its tempo long ride.
#[test]
fn steady_race_keeps_tempo_long_ride() {
    let mut i = race_plan(d("2027-03-20"), Priority::A);
    i.request.events[0].kind = EventKind::TimeTrial;
    i.with_workouts = true;
    let p = generate(&i).unwrap();
    for s in p.sessions.iter().filter(|s| s.role == Role::Long) {
        assert!(!s.format_id.clone().unwrap_or_default().starts_with("end-late"), "{}", s.title);
    }
}

/// Three ride days and no long ride: nothing to put late efforts in, and no error.
#[test]
fn three_ride_days_generate_without_long_ride() {
    let mut i = input(req(weeks(12), [0, 90, 0, 90, 0, 90, 0].map(slot)));
    i.with_workouts = true;
    let p = generate(&i).unwrap();
    // A 90 min long ride has no room for late efforts: plain, and no error.
    assert!(p.sessions.iter().all(|s| !s.format_id.as_deref().is_some_and(|f| f.starts_with("end-late"))));
    assert!(p.sessions.iter().any(|s| s.role == Role::Key));
    assert!(p.sessions.iter().all(|s| s.workout.is_some()));
}

fn plain_ride(min: u32) -> Workout {
    let req = crate::generator::GenRequest {
        kind: K::Endurance,
        duration_min: min,
        intensity: 3,
        rider: RiderProfile::default(),
        seed: 1,
        target_tss: None,
        profile: None,
        drill: None,
    };
    crate::generator::generate_format(&req, "end-steady").unwrap().workout
}

/// A plan stored with plain long rides gets their late efforts from next week on; the
/// week under way is untouched, and a rerun changes nothing.
#[test]
fn stored_future_long_rides_gain_late_efforts() {
    let mut r = Run::new(races().clone());
    let late = |s: &PlannedSession| s.format_id.as_deref().is_some_and(|f| f.starts_with("end-late"));
    let phase = |r: &Run, day: Day| r.plan.weeks.iter().find(|w| w.start == day.week_start()).unwrap().phase;
    let first_late = r.sessions.iter().find(|s| s.role == Role::Long && late(s)).expect("a late long ride").date;
    let today = first_late.week_start().shift(-14);
    r.go(today);
    // Store the plan as an older version would have: plain long rides everywhere.
    for s in r.sessions.iter_mut().filter(|s| s.role == Role::Long && late(s)) {
        s.format_id = Some("end-steady".into());
        s.title = "Endurance · steady".into();
        s.workout = Some(plain_ride(s.duration_min));
    }
    let before: Vec<PlannedSession> = r.sessions.iter().filter(|s| s.date.week_start() <= today.week_start()).cloned().collect();
    r.go(today);
    for s in r.sessions.iter().filter(|s| s.role == Role::Long && matches!(phase(&r, s.date), Phase::Build | Phase::Peak)) {
        // A ride too short for the efforts (under 2 h 30) stays plain; a rerun keeps it so.
        if s.date.week_start() > today.week_start() && s.duration_min >= 150 {
            assert!(late(s), "{}: {:?} {:?} {:?} first_late {first_late}", s.date, s.format_id, s.kind, phase(&r, s.date));
        }
    }
    let after: Vec<PlannedSession> = r.sessions.iter().filter(|s| s.date.week_start() <= today.week_start()).cloned().collect();
    assert_eq!(before, after);
    let again = r.go(today);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    // A long ride the rider moved or pinned is left as it is.
    let pinned = r.sessions.iter().find(|s| s.role == Role::Long && late(s) && s.date.week_start() > today.week_start()).unwrap().id.clone();
    r.set(&pinned, |s| {
        s.pinned = true;
        s.format_id = Some("end-steady".into());
    });
    let again = r.go(today);
    assert!(!again.write.iter().any(|s| s.id == pinned), "{again:?}");
}

// ---------------------------------------------------------------------------
// The second key steered by the zones ridden (D-53)
// ---------------------------------------------------------------------------

#[test]
fn steer_picks_the_zone_most_short() {
    use super::generate::steer_second_key;
    let target = [0.10, 0.45, 0.35, 0.10];
    let ridden = [0.10, 0.10, 0.40, 0.40];
    assert_eq!(steer_second_key(target, ridden, &[K::Threshold, K::Vo2max]), Some(K::Threshold));
    // Z3 is the sweet spot's, or tempo's.
    assert_eq!(steer_second_key([0.5, 0.2, 0.2, 0.1], [0.1, 0.4, 0.3, 0.2], &[K::SweetSpot]), Some(K::SweetSpot));
    assert_eq!(steer_second_key([0.5, 0.2, 0.2, 0.1], [0.1, 0.4, 0.3, 0.2], &[K::Tempo]), Some(K::Tempo));
    // A shortfall under ten points steers nothing.
    assert_eq!(steer_second_key([0.25, 0.25, 0.25, 0.25], [0.20, 0.30, 0.25, 0.25], &[K::SweetSpot, K::Threshold]), None);
    // The kind must be allowed.
    assert_eq!(steer_second_key(target, ridden, &[K::Vo2max, K::Anaerobic]), None);
    assert_eq!(steer_second_key(target, [0.0; 4], &[K::Threshold]), None);
}

fn ride_zones(day: Day, zone_s: [u32; 6]) -> Activity {
    let mut a = ride(&format!("z{day}"), day, Sport::Cycling, 60.0);
    a.analysis = Some(crate::analytics::ride::RideAnalysis { zone_s: Some(zone_s), ..Default::default() });
    a
}

#[test]
fn recent_zones_sums_the_28_days_before_the_week() {
    let wed = d(MON).shift(30);
    let ws = wed.week_start();
    let hr = {
        let mut a = ride("hr", ws.shift(-3), Sport::Cycling, 40.0);
        a.analysis = Some(crate::analytics::ride::RideAnalysis { hr_zone_s: Some([100, 100, 10, 20, 30]), ..Default::default() });
        a
    };
    let acts = vec![
        ride_zones(ws.shift(-1), [0, 0, 100, 200, 300, 400]),
        ride_zones(ws.shift(-28), [0, 0, 1, 2, 3, 4]),
        // Outside: the current week, and one day too early.
        ride_zones(ws, [0, 0, 1000, 1000, 1000, 1000]),
        ride_zones(ws.shift(-29), [0, 0, 1000, 1000, 1000, 1000]),
        hr,
    ];
    let z = recent_zones(&acts, 0, wed).unwrap();
    assert_eq!(z, [111.0, 222.0, 333.0, 404.0]);
    assert_eq!(recent_zones(&acts, 0, wed.shift(-2)), recent_zones(&acts, 0, wed));
    assert_eq!(recent_zones(&[], 0, wed), None);
}

/// The 16-week polarized plan of [`run16`], drafted with `zones` ridden.
fn zoned_plan(zones: Option<[f64; 4]>) -> PlanDraft {
    let mut q = req(weeks(16), [120, 105, 105, 105, 105, 150, 180].map(slot));
    q.current_hours = Some(9.5);
    q.style = PlanStyle::Polarized;
    q.rest_days = Some(1);
    let mut i = input(q);
    i.profile.experience = Experience::OneToThree;
    i.profile.weekly_hours = 9.5;
    (i.current.ctl, i.current.atl) = (70.0, 70.0);
    i.with_workouts = true;
    i.recent_zones = zones;
    generate(&i).unwrap()
}

fn key_kinds_in(p: &PlanDraft, phase: Phase) -> Vec<K> {
    p.sessions
        .iter()
        .filter(|s| s.role == Role::Key)
        .filter(|s| p.weeks.iter().any(|w| w.phase == phase && s.date.week_start() == w.start))
        .filter_map(|s| match s.kind {
            SessionKind::Workout { workout_kind } => Some(workout_kind),
            _ => None,
        })
        .collect()
}

#[test]
fn second_key_follows_the_zones_ridden() {
    let plain = zoned_plan(None);
    // All the hard riding was Z6: Z4 is the zone most short for raising FTP.
    let steered = zoned_plan(Some([0.0, 0.0, 0.0, 3600.0]));
    let before = key_kinds_in(&plain, Phase::Peak);
    let after = key_kinds_in(&steered, Phase::Peak);
    assert!(before.contains(&K::Anaerobic), "{before:?}");
    assert!(!after.contains(&K::Anaerobic), "{after:?}");
    assert!(after.contains(&K::Threshold), "{after:?}");
    // The first key of every week stays.
    // (Days order the two keys, so: every week still has a key it had before.)
    for ((_, a), (_, b)) in week_keys(&plain).iter().zip(week_keys(&steered).iter()) {
        assert!(a.is_empty() || a.iter().any(|k| b.contains(k)), "{a:?} became {b:?}");
    }
    // Recovery weeks, tests and races are as they were.
    assert_eq!(phases_of(&plain), phases_of(&steered));
}

/// The window ends the day before the week's Monday: replans on two days of one week,
/// with no new ride between them, give the same plan; the week under way keeps its keys.
#[test]
fn zones_do_not_move_the_week_under_way_or_its_reruns() {
    let mut r = run16(None);
    // The week's rest day, the sessions before it ridden.
    let this_week = r.plan.weeks[4].start;
    let wed = (0..7).map(|k| this_week.shift(k)).find(|day| r.on(*day).is_none()).expect("a rest day");
    r.ride_all(d(MON), wed);
    for a in r.rides.iter_mut() {
        a.analysis = Some(crate::analytics::ride::RideAnalysis { zone_s: Some([0, 0, 0, 0, 0, 3000]), ..Default::default() });
    }
    let keys = |r: &Run, ws: Day| -> Vec<(Day, SessionKind)> {
        r.week(ws).into_iter().filter(|s| s.role == Role::Key).map(|s| (s.date, s.kind.clone())).collect()
    };
    let before = keys(&r, this_week);
    let f = fitness_at(wed, -10.0);
    r.fitness = Some(f);
    r.go(wed);
    assert_eq!(keys(&r, this_week), before);
    let again = r.go(wed);
    assert!(again.write.is_empty() && again.remove.is_empty(), "{again:?}");
    // Thursday morning, nothing ridden since: the fitness as projected.
    r.fitness = Some(projection::step(f, 0.0));
    let next = r.go(wed.shift(1));
    assert!(next.write.is_empty() && next.remove.is_empty(), "{next:?}");
    assert_eq!(keys(&r, this_week), before);
}

/// Key kinds of each loading week of `p`, in date order.
fn week_keys(p: &PlanDraft) -> Vec<(Phase, Vec<K>)> {
    p.weeks
        .iter()
        .filter(|w| is_loading(w.phase))
        .map(|w| {
            let mut ks: Vec<&PlannedSession> =
                p.sessions.iter().filter(|s| s.role == Role::Key && s.date.week_start() == w.start).collect();
            ks.sort_by_key(|s| s.date);
            let kinds = ks
                .iter()
                .filter_map(|s| match s.kind {
                    SessionKind::Workout { workout_kind } => Some(workout_kind),
                    _ => None,
                })
                .collect();
            (w.phase, kinds)
        })
        .collect()
}

/// Steering never doubles a kind in a week that had two different ones: with a race kind
/// as the first key, and with the remap of new riders after it.
#[test]
fn steering_never_doubles_the_first_key() {
    let race = d("2027-03-13");
    for experience in [Experience::OneToThree, Experience::None] {
        // The shortfall points at each hard zone in turn.
        for z in 0..4 {
            let mut zones = [0.0; 4];
            zones[(z + 1) % 4] = 3600.0;
            let make = |zones| {
                let mut i = race_plan(race, Priority::A);
                i.profile.experience = experience;
                i.recent_zones = zones;
                generate(&i).unwrap()
            };
            let (plain, steered) = (week_keys(&make(None)), week_keys(&make(Some(zones))));
            for ((_, a), (phase, b)) in plain.iter().zip(&steered) {
                let dup = |v: &[K]| v.len() >= 2 && v[0] == v[1];
                if !dup(a) {
                    assert!(!dup(b), "{experience:?} zone {z} {phase:?}: {a:?} became {b:?}");
                }
            }
        }
    }
}

/// A race plan steers within the race's own kinds, split evenly: a road race's Build keys
/// are threshold and VO2max, whatever was ridden.
#[test]
fn race_steering_stays_among_the_race_kinds() {
    let race = d("2027-03-13");
    for zones in [[3600.0, 0.0, 0.0, 0.0], [0.0, 3600.0, 0.0, 0.0], [0.0, 0.0, 3600.0, 0.0], [0.0, 0.0, 0.0, 3600.0]] {
        let mut i = race_plan(race, Priority::A);
        i.recent_zones = Some(zones);
        for (phase, kinds) in week_keys(&generate(&i).unwrap()) {
            if phase == Phase::Build {
                assert!(kinds.iter().all(|k| matches!(k, K::Threshold | K::Vo2max)), "{zones:?}: {kinds:?}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Strength sessions (D-63)
// ---------------------------------------------------------------------------

use crate::strength::{self, Feedback, StrengthSession};

fn strength_session(id: &str, date: Day, kind: StrengthSession) -> PlannedSession {
    PlannedSession {
        role: Role::Strength,
        title: kind.title().into(),
        duration_min: 40,
        target_tss: 0.0,
        ..session(id, date, SessionKind::Strength { session: kind, exercises: strength::build(kind, 0, 3, &strength::Equipment::default(), &|_| 0) })
    }
}

/// A strength recording of `min` minutes, 8 TSS by heart rate.
fn gym(id: &str, date: Day, min: u32, name: Option<&str>) -> Activity {
    Activity { workout_name: name.map(Into::into), moving_s: min * 60, duration_s: min * 60, ..ride(id, date, Sport::Strength, 8.0) }
}

fn states(sessions: &[PlannedSession], acts: &[Activity], today: Day) -> Vec<SessionState> {
    session_states(sessions, acts, &BTreeMap::new(), 0, today)
}

#[test]
fn strength_never_touches_the_ride_plan() {
    let (plan, rides) = plan8();
    let today = plan.weeks[1].start.shift(1);
    let i = input(plan.request.clone());
    let go = |sessions: &[PlannedSession]| {
        replan(&ReplanInput {
            plan: &plan,
            sessions,
            activities: &[],
            library: &BTreeMap::new(),
            overrides: &[],
            tz_offset_min: 0,
            today,
            profile: i.profile.clone(),
            rider: i.rider.clone(),
            current: i.current.clone(),
            fitness: None,
            fatigue: None,
            recent_zones: None,
            with_workouts: true,
        })
        .unwrap()
    };
    let mine = |k: i32, f: fn(&mut PlannedSession)| {
        let mut s = strength_session(&format!("s{k}"), today.shift(k), StrengthSession::Legs);
        s.plan_id = Some(plan.id.clone());
        f(&mut s);
        s
    };
    let mut with = rides.clone();
    with.extend([mine(-1, |_| {}), mine(0, |_| {}), mine(2, |s| s.pinned = true), mine(4, |s| s.skipped = true), mine(5, |_| {})]);
    assert_eq!(go(&with), go(&rides));
}

#[test]
fn strength_matches_strength_recordings_only() {
    let day = d("2026-12-22");
    let legs = [strength_session("legs", day, StrengthSession::Legs)];
    let status = |acts: &[Activity]| status_of(&states(&legs, acts, day), "legs").0;
    assert_eq!(status(&[ride("r", day, Sport::Cycling, 50.0)]), SessionStatus::Today);
    assert_eq!(status(&[gym("g", day, 25, None)]), SessionStatus::Done);
    assert_eq!(status(&[gym("g", day, 12, None)]), SessionStatus::Today, "a short unrelated one");
    // The rider can count it.
    let counted = [PlannedSession { activity_id: Some("g".into()), ..legs[0].clone() }];
    assert_eq!(status_of(&states(&counted, &[gym("g", day, 12, None)], day), "legs").0, SessionStatus::Done);

    // A ride session takes no strength recording, even one linked to it.
    let easy = [PlannedSession { activity_id: Some("g".into()), ..easy("e", day) }];
    assert_eq!(status_of(&states(&easy, &[gym("g", day, 60, None)], day), "e").0, SessionStatus::Today);
    // Nor a strength session a linked ride.
    let linked = [PlannedSession { activity_id: Some("r".into()), ..legs[0].clone() }];
    assert_eq!(status_of(&states(&linked, &[ride("r", day, Sport::Cycling, 50.0)], day), "legs").0, SessionStatus::Today);
}

#[test]
fn one_recording_goes_to_the_session_of_its_name() {
    let day = d("2026-12-22");
    let s = [strength_session("legs", day, StrengthSession::Legs), strength_session("core", day, StrengthSession::CoreB)];
    let st = states(&s, &[gym("g", day, 45, Some("Core B"))], day);
    assert_eq!((status_of(&st, "legs").0, status_of(&st, "core").0), (SessionStatus::Today, SessionStatus::Done));
    // On a day with legs only, a core recording is not legs, however long.
    let st = states(&s[..1], &[gym("g", day, 45, Some("Core B"))], day);
    assert_eq!(status_of(&st, "legs").0, SessionStatus::Today);
}

#[test]
fn an_unnamed_recording_goes_to_the_closest_length() {
    let day = d("2026-12-22");
    let core = PlannedSession { duration_min: 25, ..strength_session("core", day, StrengthSession::CoreA) };
    let legs = PlannedSession { duration_min: 40, ..strength_session("legs", day, StrengthSession::Legs) };
    let of = |s: &[PlannedSession], acts: &[Activity]| {
        let st = states(s, acts, day);
        ["legs", "core"].map(|id| st.iter().find(|x| x.id == id).unwrap().activity_id.clone())
    };
    for s in [[core.clone(), legs.clone()], [legs, core]] {
        assert_eq!(of(&s, &[gym("g", day, 25, None)]), [None, Some("g".to_string())]);
        assert_eq!(of(&s, &[gym("g", day, 44, None)]), [Some("g".to_string()), None]);
        let both = [gym("long", day, 42, None), gym("short", day, 24, None)];
        assert_eq!(of(&s, &both), [Some("long".to_string()), Some("short".to_string())]);
    }
}

#[test]
fn core_a_is_not_core_b() {
    let day = d("2026-12-22");
    let b = [strength_session("b", day, StrengthSession::CoreB)];
    assert_eq!(status_of(&states(&b, &[gym("g", day, 45, Some("Core A"))], day), "b").0, SessionStatus::Today);
    let short = [strength_session("s", day, StrengthSession::ShortLegs)];
    assert_eq!(status_of(&states(&short, &[gym("g", day, 45, Some("Legs"))], day), "s").0, SessionStatus::Done);
}

#[test]
fn strength_today_stays_open_after_a_ride() {
    let day = d("2026-12-22");
    let s = [strength_session("legs", day, StrengthSession::Legs)];
    let acts = [ride("r", day, Sport::Cycling, 80.0)];
    assert_eq!(status_of(&states(&s, &acts, day), "legs").0, SessionStatus::Today);
    assert_eq!(status_of(&states(&s, &acts, day.shift(1)), "legs").0, SessionStatus::Missed);
}

#[test]
fn strength_is_not_hard_nor_eased_nor_exported() {
    let (plan, rides) = plan8();
    let s = PlannedSession { plan_id: Some(plan.id.clone()), ..strength_session("legs", plan.weeks[0].start.shift(2), StrengthSession::Legs) };
    assert!(s.is_strength() && !s.is_hard() && !can_ease(&s, ease_base(&s), false));
    let mut all = rides.clone();
    all.push(s);
    assert_eq!(export_names(&plan, &all).len(), export_names(&plan, &rides).len());
}

#[test]
fn a_strength_day_alone_shows_no_signal() {
    let day = d("2026-12-22");
    let s = [strength_session("legs", day, StrengthSession::Legs)];
    let out = signals(&SignalInput {
        form: Some(form(-40.0, 60.0)),
        monotony: None,
        activities: &[],
        sessions: &s,
        library: &BTreeMap::new(),
        tz_offset_min: 0,
        today: day,
    });
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn strength_session_serde() {
    let s = PlannedSession { feedback: Some(Feedback::TooHard), ..strength_session("legs", d("2026-12-22"), StrengthSession::ShortLegs) };
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!((&v["role"], &v["kind"]["type"], &v["kind"]["session"], &v["feedback"]), (
        &serde_json::json!("strength"),
        &serde_json::json!("strength"),
        &serde_json::json!("shortLegs"),
        &serde_json::json!("tooHard"),
    ));
    assert_eq!(v["kind"]["exercises"][0]["work"], serde_json::json!({ "reps": 8 }));
    assert_eq!(serde_json::from_value::<PlannedSession>(v).unwrap(), s);
    let old = serde_json::to_value(easy("e", d("2026-12-22"))).unwrap();
    assert!(old.get("feedback").is_none());
    assert_eq!(serde_json::from_value::<PlannedSession>(old).unwrap().feedback, None);
}

// ---------------------------------------------------------------------------
// Less time, another day
// ---------------------------------------------------------------------------

/// Seconds at threshold or above, and the highest power, of a session's workout.
fn work(s: &PlannedSession) -> (f64, f64) {
    use crate::workout::StepTarget;
    let steps = s.workout.as_ref().unwrap().timeline().steps();
    let powers = || steps.iter().filter_map(|x| match x.target {
        StepTarget::Steady { power } => Some((power, f64::from(x.duration_s))),
        _ => None,
    });
    (powers().filter(|p| p.0 >= 0.88).map(|p| p.1).sum(), powers().map(|p| p.0).fold(0.0, f64::max))
}

fn generated(kind: K, minutes: u32, tss: f64) -> PlannedSession {
    let (rider, prof) = (RiderProfile::default(), TrainingProfile::default());
    let mut s = session("s", d("2026-11-25"), SessionKind::Workout { workout_kind: kind });
    let g = super::generate::build_workout(kind, minutes, 3, tss, &rider, &prof, 7, None, &[], None);
    (s.role, s.intensity, s.duration_min, s.target_tss) = (Role::Key, 3, minutes, g.tss);
    (s.title, s.format_id, s.workout) = (g.workout.name.clone(), Some(g.format_id), Some(g.workout));
    s
}

#[test]
fn less_time_loses_intervals_not_intensity() {
    let (rider, prof) = (RiderProfile::default(), TrainingProfile::default());
    for (kind, tss) in [(K::Threshold, 85.0), (K::Vo2max, 85.0), (K::SweetSpot, 80.0)] {
        let s = generated(kind, 75, tss);
        let short = shorten(&s, 45, &rider, &prof).unwrap();
        let ((work_a, top_a), (work_b, top_b)) = (work(&s), work(&short));
        assert_eq!((short.kind.clone(), short.intensity, short.duration_min), (s.kind.clone(), 3, 45));
        assert!((short.workout.as_ref().unwrap().total_duration_s() as f64 / 60.0 - 45.0).abs() <= 3.0, "{kind:?}");
        assert!(work_b > 0.0 && work_b < work_a, "{kind:?}: {work_a} -> {work_b}");
        assert!((top_a - top_b).abs() <= 0.06, "{kind:?}: {top_a} -> {top_b}");
        assert!(short.target_tss < s.target_tss);
        assert_eq!(shorten(&s, 45, &rider, &prof), Some(short), "same session, same workout");
    }
}

#[test]
fn less_time_only_for_a_generated_ride_and_a_shorter_time() {
    let (rider, prof) = (RiderProfile::default(), TrainingProfile::default());
    let s = generated(K::Endurance, 60, 45.0);
    assert!(shorten(&s, 60, &rider, &prof).is_none());
    assert!(shorten(&s, MIN_SHORT_MIN - 1, &rider, &prof).is_none());
    assert!(!can_shorten(&PlannedSession { kind: SessionKind::FtpTest, ..s.clone() }));
    assert!(!can_shorten(&PlannedSession { kind: SessionKind::Library { workout_id: "w".into() }, ..s }));
}

#[test]
fn another_day_prefers_a_free_day_away_from_hard_ones() {
    let day = |date: &str, minutes: u32, rides: Vec<PlannedSession>| MoveDay {
        date: d(date),
        slot: DaySlot { ride: minutes > 0, minutes },
        rides,
        ridden: false,
    };
    let on = |id: &str, date: &str, k: K, role: Role| {
        let mut s = generated(k, 60, 50.0);
        (s.id, s.date, s.role) = (id.into(), d(date), role);
        s
    };
    let moving = on("m", "2026-11-25", K::Threshold, Role::Key);
    let mut days = vec![
        day("2026-11-25", 60, vec![moving.clone()]),
        day("2026-11-26", 90, vec![]),
        day("2026-11-27", 90, vec![on("e", "2026-11-27", K::Endurance, Role::Easy)]),
        day("2026-11-28", 180, vec![on("l", "2026-11-28", K::Vo2max, Role::Key)]),
        day("2026-11-29", 30, vec![]),
    ];
    let o = day_options(&moving, &days);
    assert_eq!(o.iter().map(|x| x.best).collect::<Vec<_>>(), [true, false, false, false]);
    assert!(o[1].note.as_deref().unwrap().starts_with("The day before"));
    assert!(o[3].note.as_deref().unwrap().starts_with("The day after"));
    // Ridden days and race days are not offered.
    days[1].ridden = true;
    days[2].rides[0].role = Role::Event;
    assert_eq!(day_options(&moving, &days).iter().map(|x| x.date).collect::<Vec<_>>(), [d("2026-11-28"), d("2026-11-29")]);
}
