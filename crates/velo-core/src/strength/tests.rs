use std::collections::BTreeSet;

use super::*;
use crate::analytics::day::Day;

const SESSIONS: [StrengthSession; 4] =
    [StrengthSession::Legs, StrengthSession::ShortLegs, StrengthSession::CoreA, StrengthSession::CoreB];

/// The names used, each checked against Garmin's published exercise list (2026-12-24).
const GARMIN_NAMES: [&str; 71] = [
    "CALF_RAISE/SINGLE_LEG_BENT_KNEE_CALF_RAISE",
    "CALF_RAISE/SINGLE_LEG_STANDING_CALF_RAISE",
    "CALF_RAISE/SINGLE_LEG_STANDING_DUMBBELL_CALF_RAISE",
    "CALF_RAISE/STANDING_CALF_RAISE",
    "CRUNCH/HOLLOW_ROCK",
    "CRUNCH/MCGILL_CURL_UP",
    "DEADLIFT/BARBELL_DEADLIFT",
    "DEADLIFT/SINGLE_LEG_ROMANIAN_DEADLIFT_WITH_DUMBBELL",
    "HIP_RAISE/BARBELL_HIP_THRUST_ON_FLOOR",
    "HIP_RAISE/HIP_RAISE",
    "HIP_RAISE/KETTLEBELL_SWING",
    "HIP_RAISE/MARCHING_HIP_RAISE",
    "HIP_RAISE/SINGLE_LEG_HIP_RAISE",
    "HIP_RAISE/SINGLE_LEG_HIP_RAISE_WITH_FOOT_ON_BENCH",
    "HIP_STABILITY/BAND_SIDE_LYING_LEG_RAISE",
    "HIP_STABILITY/DEAD_BUG",
    "HIP_STABILITY/FIRE_HYDRANT_KICKS",
    "HIP_STABILITY/HIP_CIRCLES",
    "HIP_STABILITY/INNER_THIGH_LIFT",
    "HIP_STABILITY/LATERAL_WALKS_WITH_BAND_AT_ANKLES",
    "HIP_STABILITY/SIDE_LYING_LEG_RAISE",
    "HYPEREXTENSION/BACK_EXTENSION_WITH_OPPOSITE_ARM_AND_LEG_REACH",
    "HYPEREXTENSION/HOLLOW_HOLD_AND_ROLL",
    "HYPEREXTENSION/KNEELING_SUPERMAN",
    "HYPEREXTENSION/ONE_ARM_ROW_WITH_BAND",
    "HYPEREXTENSION/SUPERMAN_FROM_FLOOR",
    "LEG_CURL/BAND_GOOD_MORNING",
    "LEG_CURL/SINGLE_LEG_SLIDING_LEG_CURL",
    "LEG_CURL/SLIDING_LEG_CURL",
    "LEG_RAISE/HANGING_KNEE_RAISE",
    "LEG_RAISE/HANGING_LEG_RAISE",
    "LEG_RAISE/LYING_STRAIGHT_LEG_RAISE",
    "LUNGE/DUMBBELL_BULGARIAN_SPLIT_SQUAT",
    "LUNGE/LUNGE",
    "LUNGE/SIDE_LUNGE",
    "LUNGE/WALKING_LUNGE",
    "PLANK/KNEELING_PLANK",
    "PLANK/PLANK",
    "PLANK/PLANK_WITH_LEG_LIFT",
    "PLANK/SIDE_PLANK",
    "PLANK/SIDE_PLANK_WITH_FEET_ON_BENCH",
    "PLANK/SIDE_PLANK_WITH_LEG_LIFT",
    "PLANK/WIDE_STANCE_PLANK_WITH_OPPOSITE_ARM_AND_LEG_LIFT",
    "PLYO/ALTERNATING_JUMP_LUNGE",
    "PLYO/BODY_WEIGHT_JUMP_SQUAT",
    "PLYO/LATERAL_LEAP_AND_HOP",
    "PLYO/LATERAL_PLYO_SQUATS",
    "PULL_UP/BAND_ASSISTED_CHIN_UP",
    "PULL_UP/CHIN_UP",
    "PULL_UP/JUMPING_PULL_UPS",
    "PULL_UP/PULL_UP",
    "PUSH_UP/DECLINE_PUSH_UP",
    "PUSH_UP/INCLINE_PUSH_UP",
    "PUSH_UP/PUSH_UP",
    "ROW/DUMBBELL_ROW",
    "SHOULDER_STABILITY/FLOOR_I_RAISE",
    "SHOULDER_STABILITY/FLOOR_T_RAISE",
    "SHOULDER_STABILITY/FLOOR_Y_RAISE",
    "SQUAT/AIR_SQUAT",
    "SQUAT/BARBELL_BACK_SQUAT",
    "SQUAT/BOX_STEP_SQUAT",
    "SQUAT/DUMBBELL_SPLIT_SQUAT",
    "SQUAT/DUMBBELL_STEP_UP",
    "SQUAT/GOBLET_SQUAT",
    "SQUAT/PARTIAL_SINGLE_LEG_SQUAT",
    "SQUAT/PISTOL_SQUAT",
    "SQUAT/SINGLE_LEG_BENCH_SQUAT",
    "SQUAT/STAGGERED_SQUAT",
    "SQUAT/STEP_UP",
    "SQUAT/SUMO_SQUAT",
    "WARM_UP/CAT_CAMEL",
];

fn gear() -> Equipment {
    Equipment::default()
}

/// Dumbbells and a chair.
fn weights(kg: &[f64]) -> Equipment {
    Equipment { dumbbells: kg.to_vec(), ..gear() }
}

fn top(l: &Ladder) -> u16 {
    doses(l, &gear()).len() as u16 - 1
}

fn ladder(first: &str) -> &'static Ladder {
    LADDERS.iter().find(|l| l.steps[0].exercise == first).unwrap()
}

#[test]
fn every_exercise_is_in_one_ladder_and_well_formed() {
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for l in LADDERS {
        assert!(ids.insert(l.id), "{} twice", l.id);
        for s in l.steps {
            assert!(seen.insert(s.exercise), "{} twice", s.exercise);
            assert_eq!(ladder_of(s.exercise).unwrap().id, l.id);
            assert!(s.from < s.to, "{}", s.exercise);
            // The watch has no animation: the note says the starting position and the movement.
            assert!((60..=160).contains(&s.cue.chars().count()), "{} {}", s.exercise, s.cue.chars().count());
        }
    }
    assert!(ladder_of("WARM_UP/CAT_CAMEL").is_none());
}

#[test]
fn levels_climb_through_the_steps() {
    let squat = ladder("SQUAT/AIR_SQUAT");
    let at = |n: usize| {
        let d: Dose = doses(squat, &gear())[n];
        (squat.steps[d.step].exercise, d.target)
    };
    assert_eq!(at(0), ("SQUAT/AIR_SQUAT", 8));
    assert_eq!(at(3), ("SQUAT/AIR_SQUAT", 14));
    assert_eq!(at(4), ("SQUAT/PARTIAL_SINGLE_LEG_SQUAT", 8));
    assert_eq!(top(squat), 15);
    assert_eq!(at(15), ("SQUAT/PISTOL_SQUAT", 14));

    let jump = doses(ladder("PLYO/BODY_WEIGHT_JUMP_SQUAT"), &gear());
    assert_eq!((jump[1].target, jump[2].step), (6, 1));
    let plank = doses(ladder("PLANK/KNEELING_PLANK"), &gear());
    assert_eq!((plank[0].target, plank[1].target, plank[5].target), (20, 25, 45));
}

#[test]
fn sessions_have_their_slots_and_length() {
    for kind in SESSIONS {
        for block in [0, 1] {
            for level in [0, u16::MAX] {
                let sets = if kind == StrengthSession::ShortLegs { 2 } else { 3 };
                let ex = build(kind, block, sets, &gear(), &|_| level);
                assert_eq!(ex.len(), if kind.is_legs() { 7 } else { 6 }, "{kind:?}");
                assert_eq!(ex[0].exercise, "HIP_STABILITY/HIP_CIRCLES");
                assert!(ex[..2].iter().all(|e| e.sets == 1) && ex[2..].iter().all(|e| e.sets == sets));
                let range = if kind == StrengthSession::Legs { 25..=50 } else { 15..=35 };
                let min = duration_min(&ex);
                assert!(range.contains(&min) && min.is_multiple_of(5), "{kind:?} block {block} level {level}: {min} min");
            }
        }
    }
}

#[test]
fn blocks_switch_ladders() {
    let names = |kind, block| build(kind, block, 3, &gear(), &|_| 0).into_iter().map(|e| e.exercise).collect::<Vec<_>>();
    let legs = |b| names(StrengthSession::Legs, b);
    assert_eq!(legs(0)[3], "SQUAT/AIR_SQUAT");
    assert_eq!(legs(1)[3], "SQUAT/SUMO_SQUAT");
    assert_eq!(legs(2), legs(0));
    // One ladder: it stays.
    assert_eq!(names(StrengthSession::CoreA, 0)[2], names(StrengthSession::CoreA, 1)[2]);
}

#[test]
fn garmin_names_are_the_checked_ones() {
    let mut used: BTreeSet<String> = LADDERS.iter().flat_map(|l| l.steps).map(|s| s.exercise.to_string()).collect();
    used.extend(build(StrengthSession::Legs, 0, 3, &gear(), &|_| 0).into_iter().map(|e| e.exercise));
    assert_eq!(used.into_iter().collect::<Vec<_>>(), GARMIN_NAMES);
}

// ---- progression ----

fn d(s: &str) -> Day {
    Day::parse(s).unwrap()
}

fn done(kind: StrengthSession, date: Day) -> DoneStrength {
    DoneStrength {
        date,
        legs: kind.is_legs(),
        exercises: build(kind, 0, 3, &gear(), &|_| 0),
        feedback: None,
        rpe: None,
    }
}

/// `n` leg sessions, one every 3 days, the last on 2026-12-20.
fn legs(n: i32) -> Vec<DoneStrength> {
    (0..n).map(|k| done(StrengthSession::Legs, d("2026-12-20").shift(-3 * (n - 1 - k)))).collect()
}

fn squat(done: &[DoneStrength], today: &str) -> u16 {
    levels(done, d(today), &gear()).of("squat")
}

#[test]
fn two_sessions_make_a_notch() {
    assert_eq!([0, 1, 2, 3, 4].map(|n| squat(&legs(n), "2026-12-21")), [0, 0, 1, 1, 2]);
}

#[test]
fn hard_rpe_does_not_count() {
    let with = |rpe| squat(&legs(2).into_iter().map(|s| DoneStrength { rpe, ..s }).collect::<Vec<_>>(), "2026-12-21");
    assert_eq!([None, Some(8), Some(9), Some(10)].map(with), [1, 1, 0, 0]);
}

#[test]
fn feedback_moves_one_notch() {
    let with = |n, f| {
        let mut s = legs(n);
        s.last_mut().unwrap().feedback = Some(f);
        squat(&s, "2026-12-21")
    };
    assert_eq!(with(1, Feedback::TooEasy), 1);
    assert_eq!(with(1, Feedback::TooHard), 0);
    // Three done: level 1. The fourth, too hard, adds nothing and takes one off.
    assert_eq!(with(4, Feedback::TooHard), 0);
}

#[test]
fn after_too_hard_the_way_back_takes_two_sessions() {
    let mut s = legs(6);
    s[3].feedback = Some(Feedback::TooHard);
    let at = |n: usize| squat(&s[..n], "2026-12-21");
    assert_eq!([3, 4, 5, 6].map(at), [1, 0, 0, 1]);
    // Nor does it end the gentle start.
    let mut s = legs(2);
    s[1].feedback = Some(Feedback::TooHard);
    assert_eq!(levels(&s, d("2026-12-21"), &gear()).done_legs(), 1);
}

#[test]
fn a_break_takes_one_notch_once() {
    // Level 2, last session on 20 December.
    assert_eq!(["2027-01-02", "2027-01-03", "2027-01-29"].map(|t| squat(&legs(4), t)), [2, 1, 1]);
    // Back after the break: the same notch, not another.
    let mut s = legs(4);
    s.push(done(StrengthSession::CoreA, d("2027-01-10")));
    assert_eq!(squat(&s, "2027-01-11"), 1);
}

#[test]
fn ladders_are_independent() {
    let l = levels(&legs(2), d("2026-12-21"), &gear());
    assert_eq!((l.of("squat"), l.of("plank"), l.done_legs()), (1, 0, 2));
    let l = levels(&[done(StrengthSession::CoreA, d("2026-12-20"))], d("2026-12-21"), &gear());
    assert_eq!(l.done_legs(), 0);
}

/// `n` leg sessions as the plan would give them with this equipment, one every 3 days.
fn followed(n: i32, gear: &Equipment) -> Vec<DoneStrength> {
    let mut out: Vec<DoneStrength> = vec![];
    for k in 0..n {
        let day = d("2026-01-05").shift(3 * k);
        let l = levels(&out, day, gear);
        out.push(DoneStrength { exercises: build(StrengthSession::Legs, 0, 3, gear, &|id| l.of(id)), ..done(StrengthSession::Legs, day) });
    }
    out
}

/// "SQUAT/GOBLET_SQUAT 8 kg x 10" of the exercise at `i`.
fn dose_at(ex: &[PlannedExercise], i: usize) -> String {
    let (Work::Reps(n) | Work::Seconds(n)) = ex[i].work;
    format!("{} {} kg x {n}", ex[i].exercise, ex[i].load_g.unwrap_or(0) / 1000)
}

#[test]
fn levels_stop_at_the_top() {
    let s = followed(60, &gear());
    let l = levels(&s, s[59].date, &gear());
    assert_eq!(l.of("jump"), top(ladder("PLYO/BODY_WEIGHT_JUMP_SQUAT")));
    assert_eq!(l.of("squat"), 15);
}

// ---- equipment ----

#[test]
fn every_equipment_fills_every_session() {
    let all = Equipment {
        band: true,
        dumbbells: vec![2.0, 10.0, 40.0],
        kettlebells: vec![16.0],
        barbell: Some(Barbell { from: 20.0, to: 100.0 }),
        rack: true,
        ..gear()
    };
    for mask in 0..128u32 {
        let on = |i: u32| mask & (1 << i) != 0;
        let g = Equipment {
            pull_up_bar: on(0),
            bench: on(1),
            band: on(2),
            dumbbells: if on(3) { all.dumbbells.clone() } else { vec![] },
            kettlebells: if on(4) { all.kettlebells.clone() } else { vec![] },
            barbell: all.barbell.filter(|_| on(5)),
            rack: on(5) && on(6),
        };
        for kind in SESSIONS {
            for block in 0..3 {
                for level in [0, u16::MAX] {
                    let ex = build(kind, block, 3, &g, &|_| level);
                    assert_eq!(ex.len(), if kind.is_legs() { 7 } else { 6 });
                    for e in &ex[2..] {
                        let s = ladder_of(&e.exercise).unwrap().steps.iter().find(|s| s.exercise == e.exercise).unwrap();
                        assert!(s.needs.iter().all(|n| g.has(*n)), "{g:?} {}", e.exercise);
                        assert_eq!(e.load_g.is_some(), s.start_kg > 0);
                    }
                }
            }
        }
        for l in LADDERS {
            assert!(doses(l, &g).is_sorted(), "{}", l.id);
        }
    }
}

#[test]
fn weights_take_over_where_they_help() {
    let at = |g: &Equipment, kind, i: usize| {
        (0..2).map(|b| build(kind, b, 3, g, &|_| 0)[i].exercise.clone()).collect::<Vec<_>>()
    };
    let g = weights(&[8.0, 12.0]);
    assert_eq!(at(&g, StrengthSession::Legs, 3), ["SQUAT/GOBLET_SQUAT"; 2]);
    assert_eq!(at(&g, StrengthSession::Legs, 4), ["LUNGE/DUMBBELL_BULGARIAN_SPLIT_SQUAT", "SQUAT/DUMBBELL_STEP_UP"]);
    assert_eq!(at(&g, StrengthSession::CoreA, 5), ["PULL_UP/JUMPING_PULL_UPS", "ROW/DUMBBELL_ROW"]);
    let none = Equipment { pull_up_bar: false, bench: false, ..gear() };
    assert_eq!(at(&none, StrengthSession::CoreA, 5), ["SHOULDER_STABILITY/FLOOR_I_RAISE"; 2]);
    assert_eq!(at(&none, StrengthSession::Legs, 4), ["LUNGE/LUNGE"; 2]);
}

#[test]
fn reps_first_then_the_next_weight() {
    let goblet = ladder("SQUAT/GOBLET_SQUAT");
    let list = |kg: &[f64]| doses(goblet, &weights(kg)).into_iter().map(|d| (d.load_g.unwrap() / 1000, d.target)).collect::<Vec<_>>();
    // Lighter than the start is left out; 16 is a big jump from 10, so more reps come first.
    let l = list(&[4.0, 8.0, 10.0, 16.0]);
    assert_eq!(l[..4], [(8, 8), (8, 10), (8, 12), (10, 8)]);
    assert_eq!(l[3..11], [(10, 8), (10, 10), (10, 12), (10, 14), (10, 16), (10, 18), (10, 20), (16, 8)]);
    assert_eq!(l.last(), Some(&(16, 20)));
    // Only light ones: the heaviest.
    assert_eq!(list(&[2.0, 4.0])[0], (4, 8));
}

#[test]
fn a_weight_moves_on_every_session() {
    let g = weights(&[8.0, 10.0, 12.0]);
    let s = followed(5, &g);
    let squats: Vec<String> = s.iter().map(|s| dose_at(&s.exercises, 3)).collect();
    let want = ["8 kg x 8", "8 kg x 10", "8 kg x 12", "10 kg x 8", "10 kg x 10"];
    assert_eq!(squats, want.map(|w| format!("SQUAT/GOBLET_SQUAT {w}")));

    let after = |f, rpe| {
        let mut s = followed(2, &g);
        s[1].feedback = f;
        s[1].rpe = rpe;
        dose_at(&build(StrengthSession::Legs, 0, 3, &g, &|id| levels(&s, s[1].date, &g).of(id)), 3)
    };
    assert_eq!(after(Some(Feedback::TooEasy), None), "SQUAT/GOBLET_SQUAT 10 kg x 8", "straight to the next weight");
    assert_eq!(after(Some(Feedback::TooHard), None), "SQUAT/GOBLET_SQUAT 8 kg x 8");
    assert_eq!(after(None, Some(9)), "SQUAT/GOBLET_SQUAT 8 kg x 10");
}

#[test]
fn a_change_of_equipment_keeps_the_place() {
    let before = weights(&[8.0, 10.0, 12.0]);
    let s = followed(5, &before); // the last one: 10 kg x 10, so 10 kg x 12 next
    let next = |g: &Equipment| dose_at(&build(StrengthSession::Legs, 0, 3, g, &|id| levels(&s, s[4].date, g).of(id)), 3);
    assert_eq!(next(&before), "SQUAT/GOBLET_SQUAT 10 kg x 12");
    assert_eq!(next(&weights(&[8.0, 9.0, 10.0, 12.0])), "SQUAT/GOBLET_SQUAT 10 kg x 12", "a weight more");
    assert_eq!(next(&weights(&[8.0, 12.0])), "SQUAT/GOBLET_SQUAT 12 kg x 8", "10 kg gone: from the top of 8 kg");
    assert_eq!(next(&gear()), "SQUAT/AIR_SQUAT 0 kg x 8");
    // Without the bar the hanging steps go; with it back, the rider is where they were.
    let hang = ladder("LEG_RAISE/LYING_STRAIGHT_LEG_RAISE");
    assert_eq!(doses(hang, &Equipment { pull_up_bar: false, ..gear() }).len(), 4);
}

#[test]
fn the_overview_says_what_comes_next() {
    let g = weights(&[8.0, 10.0]);
    let s = followed(2, &g);
    let o = overview(&levels(&s, s[1].date, &g), &g, 0);
    let squat = o.iter().find(|m| m.title == "Squat").unwrap();
    assert!(squat.current);
    assert_eq!((squat.now.work, squat.now.load_g), (Work::Reps(12), Some(8000)));
    assert_eq!((squat.next.as_ref().unwrap().load_g, squat.sessions_left), (Some(10000), 1));
    assert_eq!((squat.rungs.len(), squat.at), (2, 0));
    let legs: Vec<bool> = o.iter().filter(|m| m.title == "One leg").map(|m| m.current).collect();
    assert_eq!(legs, [true, false]);
    let jump = o.iter().find(|m| m.title == "Jump").unwrap();
    assert_eq!((jump.sessions_left, jump.rungs.len()), (2, 2), "two sessions done, two more to the next");
}

#[test]
fn equipment_is_tidied() {
    let g = Equipment {
        dumbbells: vec![12.0, 7.6, f64::NAN, 12.0, 900.0],
        rack: true,
        barbell: Some(Barbell { from: 60.0, to: 20.0 }),
        ..gear()
    }
    .sanitized();
    assert_eq!(g.dumbbells, [7.5, 12.0, 100.0]);
    assert_eq!(g.barbell, Some(Barbell { from: 60.0, to: 60.0 }));
    assert!(!Equipment { rack: true, ..gear() }.sanitized().rack, "a rack is for a barbell");
    let json: Equipment = serde_json::from_str(r#"{"band":true}"#).unwrap();
    assert_eq!(json, Equipment { band: true, ..gear() });
}

// ---- placement ----

use std::collections::BTreeMap;

use crate::activity::{Activity, Sport};
use crate::generator::RiderProfile;
use crate::plan::{
    CurrentLoad, DaySlot, EventKind, GenInput, Phase, Plan, PlanEvent, PlanLength, PlanRequest, PlanStyle, PlannedSession, Priority, Role,
    SessionKind, SessionState, SessionStatus, generate, last_day, session_states,
};
use crate::profile::{Goal, TrainingProfile};

/// A Monday.
const MON: &str = "2026-11-23";

fn plan_of(goal: Goal, minutes: [u32; 7], weeks: u32, race: Option<Priority>) -> (Plan, Vec<PlannedSession>) {
    let race = race.map(|priority| PlanEvent {
        date: d(MON).shift(7 * weeks as i32 - 2),
        name: None,
        kind: EventKind::RoadRace,
        priority,
    });
    let request = PlanRequest {
        start: d(MON),
        length: PlanLength::Weeks { weeks },
        goal,
        style: PlanStyle::SweetSpot,
        ftp_tests: false,
        grid: minutes.map(|m| DaySlot { ride: m > 0, minutes: m }),
        seed: 42,
        current_hours: None,
        rest_days: None,
        events: race.into_iter().collect(),
    };
    let draft = generate(&GenInput {
        request: request.clone(),
        profile: TrainingProfile { weekly_hours: 8.0, ..Default::default() },
        rider: RiderProfile::default(),
        current: CurrentLoad { ctl: 50.0, atl: 50.0, weekly_tss: Some(330.0), weekly_hours: Some(6.5), best_weekly_tss: None },
        with_workouts: false,
        recent_zones: None,
    })
    .unwrap();
    let plan = Plan {
        id: "p".into(),
        updated_at: 1,
        deleted: false,
        created_at: 1,
        name: draft.name,
        request,
        weeks: draft.weeks,
        grid_changes: Vec::new(),
        anchor: None,
    };
    let rides = draft
        .sessions
        .into_iter()
        .enumerate()
        .map(|(i, s)| PlannedSession { id: format!("s{i}"), plan_id: Some("p".into()), updated_at: 1, ..s })
        .collect();
    (plan, rides)
}

/// A plan being followed: the ride days and the strength sessions stored so far.
struct Run {
    plan: Plan,
    days: BTreeMap<Day, RideDay>,
    sessions: Vec<PlannedSession>,
    acts: Vec<Activity>,
    levels: Levels,
    tired: bool,
    enabled: bool,
}

const WEEK: [Option<RideDay>; 7] = {
    use RideDay::*;
    // Tue and Thu hard, Fri off, Sat long.
    [Some(Easy), Some(Hard), Some(Easy), Some(Hard), None, Some(Long), Some(Easy)]
};

impl Run {
    /// 8 weeks, each with the same ride days.
    fn with(week: [Option<RideDay>; 7]) -> Run {
        let (plan, _) = plan_of(Goal::RaiseFtp, [60, 60, 60, 60, 60, 180, 60], 8, None);
        let days = plan
            .weeks
            .iter()
            .flat_map(|w| (0..7).filter_map(move |k| week[k as usize].map(|x| (w.start.shift(k), x))))
            .collect();
        Run { plan, days, sessions: vec![], acts: vec![], levels: Levels::default(), tired: false, enabled: true }
    }

    fn states(&self, today: Day) -> Vec<SessionState> {
        session_states(&self.sessions, &self.acts, &BTreeMap::new(), 0, today)
    }

    fn go(&mut self, today: Day) -> StrengthLayout {
        let states = self.states(today);
        let r = lay_out(&StrengthInput {
            plan: &self.plan,
            days: &self.days,
            sessions: &self.sessions,
            states: &states,
            levels: &self.levels,
            gear: &gear(),
            today,
            tired: self.tired,
            enabled: self.enabled,
        });
        self.sessions.retain(|s| !r.remove.contains(&s.id) && !r.write.iter().any(|w| w.id == s.id));
        self.sessions.extend(r.write.iter().cloned());
        self.sessions.sort_by_key(|s| (s.date, s.id.clone()));
        r
    }

    /// Days of a week (0 = Monday) with legs, or core, not skipped.
    fn on(&self, week: i32, legs: bool) -> Vec<i32> {
        let m = d(MON).shift(7 * week);
        self.sessions
            .iter()
            .filter(|s| kind(s).is_legs() == legs && !s.skipped && s.date.week_start() == m)
            .map(|s| s.date.since(m))
            .collect()
    }

    fn get(&mut self, date: Day, legs: bool) -> &mut PlannedSession {
        self.sessions.iter_mut().find(|s| s.date == date && kind(s).is_legs() == legs).unwrap()
    }

    /// Records the session of `date` on the watch.
    fn do_it(&mut self, date: Day, legs: bool) {
        let s = self.get(date, legs).clone();
        self.acts.push(gym(&format!("g-{}", s.id), date, &s.title));
    }
}

fn kind(s: &PlannedSession) -> StrengthSession {
    match s.kind {
        SessionKind::Strength { session, .. } => session,
        _ => panic!("not strength"),
    }
}

fn gym(id: &str, date: Day, name: &str) -> Activity {
    use crate::activity::{NewActivity, Source};
    let mut a = Activity::from_samples(
        NewActivity {
            id: id.into(),
            now_ms: 1,
            start_time_ms: date.start_ms(0) + 18 * 3_600_000,
            name: name.into(),
            source: Source::App,
            sport: Sport::Strength,
            workout_name: Some(name.into()),
            duration_s: 2400,
            ftp_w: None,
            planned_tss: None,
            rpe: None,
            notes: None,
            bike_id: None,
            hr: None,
            workout_id: None,
            session_id: None,
        },
        &[],
    )
    .unwrap();
    a.moving_s = 2400;
    a
}

/// Every placement rule, for sessions the plan placed itself.
fn assert_rules(plan: &Plan, days: &BTreeMap<Day, RideDay>, sessions: &[PlannedSession], what: &str) {
    let races = plan.request.targets();
    let of = |legs: bool| sessions.iter().filter(move |s| kind(s).is_legs() == legs).map(|s| s.date).collect::<Vec<_>>();
    let (legs, core) = (of(true), of(false));
    for v in [&legs, &core] {
        assert!(v.windows(2).all(|w| w[1].since(w[0]) >= 2), "{what}: too close {v:?}");
    }
    assert!(legs.iter().all(|l| !core.contains(l)), "{what}: two on a day, legs {legs:?} core {core:?}");
    for l in &legs {
        assert!(matches!(days.get(l), Some(RideDay::Hard | RideDay::Easy)), "{what}: legs on {l}");
        let eve = days.get(&l.shift(1));
        assert!(matches!(eve, None | Some(RideDay::Easy)), "{what}: legs on the eve, {l}");
        for r in &races {
            let (_, before, after) = r.priority.window();
            assert!(!(-after..=before).contains(&r.date.since(*l)), "{what}: legs {l} near the race");
        }
    }
    for c in &core {
        assert!(matches!(days.get(c), Some(k) if *k != RideDay::Race), "{what}: core on {c}");
        if plan.week_of(*c).unwrap().phase == Phase::Taper {
            assert!(races.iter().all(|r| !(0..=3).contains(&r.date.since(*c))), "{what}: core {c} close to the race");
        }
    }
    for w in &plan.weeks {
        let n = |v: &[Day]| v.iter().filter(|x| x.week_start() == w.start).count();
        let (l, c) = match w.phase {
            Phase::Base => (2, 2),
            Phase::Build | Phase::Peak => (1, 2),
            Phase::Recovery => (1, 1),
            Phase::Taper => (0, 1),
        };
        assert!(n(&legs) <= l && n(&core) <= c, "{what}: week {} {:?}", w.index, w.phase);
    }
}

#[test]
fn rules_hold_over_many_plans() {
    let grids = [[0, 60, 0, 75, 0, 90, 180], [0, 75, 75, 75, 0, 90, 180], [90, 90, 90, 90, 90, 180, 120]];
    for goal in Goal::ALL {
        for (g, grid) in grids.iter().enumerate() {
            for race in [None, Some(Priority::A), Some(Priority::B), Some(Priority::C)] {
                let what = format!("{goal:?} grid {g} race {race:?}");
                let (plan, rides) = plan_of(goal, *grid, 12, race);
                let states = session_states(&rides, &[], &BTreeMap::new(), 0, d(MON));
                let days = ride_days(&plan, &rides, &states, &[], 0);
                let mut run = Run { plan, days, sessions: vec![], acts: vec![], levels: Levels::default(), tired: false, enabled: true };
                run.go(d(MON));
                assert_rules(&run.plan, &run.days, &run.sessions, &what);
                assert!(!run.sessions.is_empty(), "{what}");
                if g == 2 && race.is_none() {
                    for w in run.plan.weeks.iter().filter(|w| matches!(w.phase, Phase::Base | Phase::Build)) {
                        let k = w.index as i32 - 1;
                        let want = if w.phase == Phase::Base { 2 } else { 1 };
                        assert_eq!((run.on(k, true).len(), run.on(k, false).len()), (want, 2), "{what} week {}", w.index);
                    }
                }
                // Again: nothing changes.
                assert_eq!(run.go(d(MON)), StrengthLayout::default(), "{what}");
            }
        }
    }
}

#[test]
fn what_a_session_record_holds() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let s = run.get(d(MON).shift(1), true).clone();
    assert_eq!((s.role, s.target_tss, s.title.as_str(), s.plan_id.as_deref()), (Role::Strength, 0.0, "Legs", Some("p")));
    assert_eq!((s.planned_date, s.pinned, s.id.as_str()), (s.date, false, "p-2026-11-23-legs1"));
    let SessionKind::Strength { exercises, .. } = &s.kind else { panic!() };
    assert_eq!(*exercises, build(StrengthSession::Legs, 0, 2, &gear(), &|_| 0), "2 sets for the first leg sessions");
    assert_eq!(s.duration_min, duration_min(exercises));
    let cores: Vec<_> = run.sessions.iter().filter(|s| s.date < d(MON).shift(7)).map(kind).filter(|k| !k.is_legs()).collect();
    assert_eq!(cores, [StrengthSession::CoreA, StrengthSession::CoreB]);
    // A recovery week: short legs; the block after it uses the other ladders.
    let rec = run.plan.weeks.iter().find(|w| w.phase == Phase::Recovery).unwrap().clone();
    let in_week = |run: &Run, m: Day| run.sessions.iter().find(|s| kind(s).is_legs() && s.date.week_start() == m).unwrap().clone();
    assert_eq!(kind(&in_week(&run, rec.start)), StrengthSession::ShortLegs);
    let SessionKind::Strength { exercises, .. } = in_week(&run, rec.start.shift(7)).kind else { panic!() };
    assert_eq!(exercises[3].exercise, "SQUAT/SUMO_SQUAT");
}

#[test]
fn legs_prefer_hard_days() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    assert_eq!(run.on(0, true), [1, 3]);
    // Core stays off the leg days when it can.
    assert!(run.on(0, false).iter().all(|k| ![1, 3].contains(k)), "{:?}", run.on(0, false));
}

#[test]
fn one_a_day_when_the_week_is_short() {
    use RideDay::*;
    let mut run = Run::with([None, Some(Hard), Some(Hard), None, Some(Hard), Some(Easy), Some(Long)]);
    // From Wednesday, nothing done: two legs, and one core on a day of its own.
    run.go(d(MON).shift(2));
    assert_eq!((run.on(0, true), run.on(0, false)), (vec![2, 4], vec![5]));
    assert_eq!(run.go(d(MON).shift(2)), StrengthLayout::default());
}

#[test]
fn no_legs_on_a_day_with_core_done() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let tue = d(MON).shift(1);
    let core = run.get(d(MON), false);
    (core.date, core.pinned) = (tue, true);
    run.go(d(MON));
    assert!(!run.on(0, true).contains(&1), "the rider's core session holds Tuesday");
    run.do_it(tue, false);
    run.go(tue);
    assert!(!run.on(0, true).contains(&1));
}

#[test]
fn no_legs_on_the_eve() {
    use RideDay::*;
    let mut run = Run::with([Some(Easy), Some(Easy), None, None, Some(Hard), Some(Long), None]);
    run.go(d(MON));
    // Monday and Tuesday are too close to hold both.
    assert_eq!(run.on(0, true).len(), 1);
    assert!(run.on(0, true)[0] <= 1);
}

#[test]
fn pinned_stays_and_counts() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    // Dragged to Friday, the eve of the long ride.
    let id = {
        let s = run.get(d(MON).shift(3), true);
        (s.date, s.pinned) = (d(MON).shift(4), true);
        s.id.clone()
    };
    run.go(d(MON));
    assert!(run.sessions.iter().any(|s| s.id == id && s.date == d(MON).shift(4)));
    assert_eq!(run.on(0, true), [1, 4]);
}

#[test]
fn dragged_to_another_week_counts_there() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let id = {
        let s = run.get(d(MON).shift(1), true);
        (s.date, s.pinned) = (d(MON).shift(8), true);
        s.id.clone()
    };
    run.go(d(MON));
    assert_eq!((run.on(0, true).len(), run.on(1, true).len()), (2, 2));
    let mut ids: Vec<_> = run.sessions.iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids.iter().filter(|x| **x == id).count(), 1);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), run.sessions.len());
    // Reset there: it stays in that week.
    let s = run.sessions.iter_mut().find(|s| s.id == id).unwrap();
    s.pinned = false;
    run.go(d(MON));
    assert_eq!((run.on(0, true).len(), run.on(1, true).len()), (2, 2));
}

#[test]
fn missed_is_made_up_this_week_only() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    // Nothing done on Tuesday: Thursday holds one, Wednesday is an eve, Sunday takes the other.
    run.go(d(MON).shift(2));
    assert_eq!(run.on(0, true), [1, 3, 6], "the missed one stays in the past");
    let next = run.on(1, true);
    // By Sunday evening, both weeks' counts are what they were.
    run.go(d(MON).shift(7));
    assert_eq!(run.on(1, true).len(), next.len());
    assert!(run.on(1, true).len() <= 2);
}

#[test]
fn a_missed_core_is_made_up_and_the_other_keeps_its_place() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    assert_eq!((run.on(0, false), kind(run.get(d(MON).shift(2), false))), (vec![0, 2], StrengthSession::CoreB));
    run.go(d(MON).shift(1));
    assert_eq!(kind(run.get(d(MON).shift(2), false)), StrengthSession::CoreB);
    let last = *run.on(0, false).last().unwrap();
    assert!(last > 2);
    assert_eq!(kind(run.get(d(MON).shift(last), false)), StrengthSession::CoreA);
}

#[test]
fn skipped_is_not_replaced() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    run.get(d(MON).shift(1), true).skipped = true;
    run.go(d(MON));
    assert_eq!(run.on(0, true), [3]);
}

#[test]
fn tired_moves_todays_legs_not_core() {
    let mut run = Run::with([Some(RideDay::Easy); 7]);
    run.go(d(MON));
    let first = run.on(0, true)[0];
    let today = d(MON).shift(first);
    run.tired = true;
    let core = run.on(0, false);
    run.go(today);
    assert!(!run.on(0, true).contains(&first));
    assert_eq!(run.on(0, true).len(), 2, "moved, not lost");
    assert_eq!(run.on(0, false), core);
    // Fresh again later that day: they keep their new day.
    run.tired = false;
    assert_eq!(run.go(today), StrengthLayout::default());
}

#[test]
fn legs_stay_today_after_the_ride() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let tue = d(MON).shift(1);
    run.do_it(d(MON), false);
    let mut ride = gym("r", tue, "Sweet spot");
    ride.sport = Sport::Cycling;
    run.acts.push(ride);
    assert_eq!(run.go(tue), StrengthLayout::default());
    let states = run.states(tue);
    assert!(run.sessions.iter().zip(&states).any(|(s, st)| s.date == tue && st.status == SessionStatus::Today));
}

#[test]
fn a_moved_ride_moves_the_record_not_the_id() {
    use RideDay::*;
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let id = run.get(d(MON).shift(3), true).id.clone();
    // Thursday becomes the eve of Friday's hard ride.
    run.days.insert(d(MON).shift(3), Easy);
    run.days.insert(d(MON).shift(4), Hard);
    run.days.insert(d(MON).shift(5), Easy);
    let r = run.go(d(MON));
    assert!(r.remove.is_empty());
    let moved = r.write.iter().find(|s| s.id == id).unwrap();
    assert_eq!((moved.date, moved.planned_date, moved.updated_at), (d(MON).shift(4), d(MON).shift(4), 2));
}

#[test]
fn progress_updates_upcoming_exercises_only() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    let before = run.sessions.clone();
    run.do_it(d(MON).shift(1), true);
    run.do_it(d(MON).shift(3), true);
    run.do_it(d(MON), false);
    run.do_it(d(MON).shift(2), false);
    let done: Vec<DoneStrength> = [1, 3].map(|k| done(StrengthSession::Legs, d(MON).shift(k))).into();
    let today = d(MON).shift(4);
    run.levels = levels(&done, today, &gear());
    let r = run.go(today);
    assert!(r.remove.is_empty() && !r.write.is_empty());
    for s in &r.write {
        let old = before.iter().find(|o| o.id == s.id).unwrap();
        assert!(kind(s).is_legs());
        assert_eq!((s.date, &s.title), (old.date, &old.title));
        let SessionKind::Strength { exercises, .. } = &s.kind else { panic!() };
        assert_eq!(exercises[2].sets, if kind(s) == StrengthSession::ShortLegs { 2 } else { 3 });
    }
    assert_eq!(run.on(0, true), [1, 3], "done ones stay");
}

#[test]
fn a_session_done_under_an_earlier_plan_counts() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    run.do_it(d(MON).shift(1), true);
    let mut old = run.get(d(MON).shift(1), true).clone();
    old.plan_id = Some("old".into());
    old.id = "old-legs".into();
    run.sessions = vec![old];
    run.go(d(MON).shift(1));
    assert_eq!(run.on(0, true), [1, 3]);
}

#[test]
fn nothing_to_place() {
    let mut run = Run::with([None; 7]);
    assert_eq!(run.go(d(MON)), StrengthLayout::default());
    let mut run = Run::with(WEEK);
    let after = last_day(&run.plan).shift(1);
    assert_eq!(run.go(after), StrengthLayout::default());
}

#[test]
fn a_shorter_plan_leaves_nothing_after_its_end() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    run.plan.weeks.truncate(3);
    let end = last_day(&run.plan);
    run.go(d(MON));
    assert!(run.sessions.iter().all(|s| s.date <= end), "{:?}", run.sessions.last().map(|s| s.date));
    assert_eq!(run.go(d(MON)), StrengthLayout::default());
}

#[test]
fn off_removes_unpinned_upcoming() {
    let mut run = Run::with(WEEK);
    run.go(d(MON));
    run.get(d(MON).shift(3), true).pinned = true;
    run.do_it(d(MON).shift(1), true);
    run.enabled = false;
    run.go(d(MON).shift(2));
    assert_eq!(run.on(0, true), [1, 3]);
    assert!(run.sessions.iter().all(|s| s.date <= d(MON).shift(3)));
}

#[test]
fn ride_days_follow_the_sessions() {
    let (plan, mut rides) = plan_of(Goal::RaiseFtp, [0, 75, 75, 75, 0, 90, 180], 8, Some(Priority::A));
    let first = |r: &[PlannedSession], role| r.iter().find(|s| s.role == role).unwrap().date;
    let (key, long) = (first(&rides, Role::Key), first(&rides, Role::Long));
    let today = d(MON);
    let map = |rides: &[PlannedSession], acts: &[Activity]| {
        ride_days(&plan, rides, &session_states(rides, acts, &BTreeMap::new(), 0, today), acts, 0)
    };
    let days = map(&rides, &[]);
    assert_eq!((days.get(&key), days.get(&long)), (Some(&RideDay::Hard), Some(&RideDay::Long)));
    assert_eq!(days.get(&last_day(&plan)), Some(&RideDay::Race));
    assert_eq!(days.get(&d(MON)), None);
    // Skipped: no ride that day. Ridden without a session: an easy day.
    rides.iter_mut().find(|s| s.date == key).unwrap().skipped = true;
    let mut out = gym("r", d(MON), "Out");
    out.sport = Sport::Cycling;
    let days = map(&rides, &[out]);
    assert_eq!((days.get(&key), days.get(&d(MON))), (None, Some(&RideDay::Easy)));
}
