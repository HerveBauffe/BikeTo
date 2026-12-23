//! Replay of the rider's plan, day by day, for checking plan-generator changes by hand.
//! Not part of the normal test run:
//!
//! ```text
//! BIKETO_SIM_DB=~/.local/share/com.biketo.app/biketo.db \
//!   cargo test -p velo-app plan_sim -- --ignored --nocapture
//! ```
//!
//! `BIKETO_SIM_MODE`: `asplanned` (default), `missed` (every 5th planned ride skipped and
//! a whole week in the middle) or `extra` (every ride +20 % TSS, plus an easy outdoor ride
//! of 90 min at IF 0.65 on a free day each week). `BIKETO_SIM_TODAY` (`YYYY-MM-DD`) is the
//! first day; default: the real today. `BIKETO_SIM_STRENGTH`: `off` (default, the setting
//! off) or the hrTSS each planned strength session is done with (D-63), such as `7`. The database is copied to a temp dir first. A week's
//! "plan" TSS and keys are as planned on its first morning.

use crate::plan::{active_plan, adapt, sessions_between};
use crate::storage;
use std::collections::BTreeMap;
use std::path::PathBuf;
use velo_core::activity::{Activity, NewActivity, Source, Sport};
use velo_core::analytics::{Day, Fitness, daily_loads, fitness_series, form_pct};
use velo_core::generator::WorkoutKind;
use velo_core::profile::TrainingProfile;
use velo_core::plan::{PlannedSession, Role, SessionKind, last_day};

const TZ: i32 = 60;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    AsPlanned,
    Missed,
    Extra,
}

/// What was ridden on one day.
#[derive(Default, Clone)]
struct DayRec {
    ridden_tss: f64,
    ridden_s: u32,
}

/// A week as planned on its first morning (a session moved day to day counts once).
#[derive(Default, Clone)]
struct WeekPlan {
    tss: f64,
    keys: Vec<String>,
    long: Option<String>,
}

fn day_ms(d: Day, hour: i64) -> i64 {
    d.start_ms(TZ) + hour * 3_600_000
}

/// Seconds in zones Z1..Z6 for a ride of `s` seconds of the given kind: 20 % easy warm-up
/// and cool-down in Z1/Z2, the rest in the zone the kind trains.
fn zones(kind: &SessionKind, s: u32) -> [u32; 6] {
    let main = match kind {
        SessionKind::Workout { workout_kind } => match workout_kind {
            WorkoutKind::Recovery => 0,
            WorkoutKind::Endurance | WorkoutKind::Openers => 1,
            WorkoutKind::Tempo => 2,
            WorkoutKind::SweetSpot | WorkoutKind::Threshold | WorkoutKind::Mixed => 3,
            WorkoutKind::Vo2max => 4,
            WorkoutKind::Anaerobic => 5,
        },
        _ => 1,
    };
    let mut z = [0; 6];
    if main <= 1 {
        z[main] = s;
        return z;
    }
    let easy = s / 5;
    z[0] = easy / 2;
    z[1] = easy - easy / 2;
    // Only part of a key ride is spent in its zone; the rest is rests between efforts.
    z[main] = (s - easy) / 2;
    z[1] += s - easy - (s - easy) / 2;
    z
}

fn kind_label(k: &SessionKind) -> String {
    match k {
        SessionKind::Workout { workout_kind } => format!("{workout_kind:?}"),
        SessionKind::Library { .. } => "Library".into(),
        SessionKind::FtpTest => "FtpTest".into(),
        SessionKind::Event => "Event".into(),
        SessionKind::GroupRide { .. } => "GroupRide".into(),
        SessionKind::Strength { session, .. } => session.title().into(),
    }
}

fn ride(sport: Sport, name: &str, start: i64, secs: u32, tss: f64, kind: Option<&SessionKind>) -> Activity {
    let id = ulid::Ulid::generate().to_string();
    let mut a = Activity::from_samples(
        NewActivity {
            id,
            now_ms: start,
            start_time_ms: start,
            name: name.into(),
            source: Source::App,
            sport,
            workout_name: Some(name.into()),
            duration_s: secs,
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
    .expect("sim activity");
    let hours = f64::from(secs) / 3600.0;
    a.moving_s = secs;
    a.duration_s = secs;
    a.tss = Some(tss);
    a.intensity_factor = Some((tss / (hours * 100.0)).max(0.0).sqrt());
    let z = kind.map_or_else(|| zones(&SessionKind::Workout { workout_kind: WorkoutKind::Endurance }, secs), |k| zones(k, secs));
    let an = a.analysis.get_or_insert_with(Default::default);
    an.zone_s = Some(z);
    a
}

fn mode() -> Mode {
    match std::env::var("BIKETO_SIM_MODE").as_deref() {
        Ok("missed") => Mode::Missed,
        Ok("extra") => Mode::Extra,
        Ok("asplanned") | Err(_) => Mode::AsPlanned,
        Ok(other) => panic!("BIKETO_SIM_MODE: asplanned | missed | extra, not {other}"),
    }
}

fn copy_db(src: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("biketo-sim-{}", ulid::Ulid::generate()));
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join("biketo.db");
    for suffix in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{src}{suffix}"));
        if from.exists() {
            std::fs::copy(&from, PathBuf::from(format!("{}{suffix}", dst.display()))).unwrap();
        }
    }
    (dir, dst)
}

#[test]
#[ignore = "replays the rider's database: BIKETO_SIM_DB=... cargo test -p velo-app plan_sim -- --ignored --nocapture"]
fn replay() {
    let src = std::env::var("BIKETO_SIM_DB").expect("BIKETO_SIM_DB: path of biketo.db");
    let mode = mode();
    let (dir, path) = copy_db(&src);
    let mut conn = storage::open(&path).unwrap();
    let strength: Option<f64> = match std::env::var("BIKETO_SIM_STRENGTH").as_deref() {
        Ok("off") | Err(_) => None,
        Ok(x) => Some(x.parse().expect("BIKETO_SIM_STRENGTH: off or a TSS")),
    };
    let training = crate::settings::all(&conn).unwrap().training.unwrap_or_default();
    let profile = TrainingProfile { strength: strength.is_some(), ..training.profile };
    storage::put(&conn, &crate::settings::TrainingSettings { updated_at: training.updated_at + 1, profile }).unwrap();

    let real_today = Day::of_ms(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64,
        TZ,
    );
    let start = std::env::var("BIKETO_SIM_TODAY").ok().map_or(real_today, |s| Day::parse(&s).expect("BIKETO_SIM_TODAY: YYYY-MM-DD"));
    let plan = active_plan(&conn).unwrap().expect("no active plan in the database");
    let last = last_day(&plan);
    // The phases before the replay, after the first morning's replan.
    adapt(&mut conn, day_ms(start, 7), TZ).unwrap();
    let before = active_plan(&conn).unwrap().expect("no active plan in the database");
    // The week left out in `missed`: the one in the middle of the simulated span.
    let mid_week = start.shift(last.since(start) / 2).week_start();

    let mut recs: BTreeMap<Day, DayRec> = BTreeMap::new();
    let mut plans: BTreeMap<Day, WeekPlan> = BTreeMap::new();
    let mut planned_rides = 0u32;
    let mut extra_done: Option<Day> = None;
    let mut lifts: BTreeMap<Day, Vec<String>> = BTreeMap::new();
    let mut tired: BTreeMap<Day, Day> = BTreeMap::new();
    let mut eased: Vec<Day> = Vec::new();
    let mut day = start;
    while day <= last {
        // The app adapts the plan when it opens, so in the morning.
        adapt(&mut conn, day_ms(day, 7), TZ).unwrap();
        let (gym, sessions): (Vec<PlannedSession>, Vec<PlannedSession>) =
            sessions_between(&conn, day, day).unwrap().into_iter().filter(|s| !s.deleted && !s.skipped).partition(|s| s.is_strength());
        if active_plan(&conn).unwrap().and_then(|p| p.anchor).is_some_and(|a| a.tired) {
            tired.entry(day.week_start()).or_insert(day);
        }
        if sessions.iter().any(|s| s.auto_note.is_some()) {
            eased.push(day);
        }
        for s in &gym {
            let mut a = ride(Sport::Strength, &s.title, day_ms(day, 20), s.duration_min * 60, 0.0, None);
            (a.tss, a.intensity_factor) = (None, None);
            let an = a.analysis.get_or_insert_with(Default::default);
            (an.zone_s, an.hr_tss) = (None, strength);
            storage::put(&conn, &a).unwrap();
            let ridden = sessions.iter().map(|r| format!("{:?}", r.role)).collect::<Vec<_>>().join("+");
            lifts.entry(day.week_start()).or_default().push(format!("{} {} ({ridden})", ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"][day.weekday() as usize], s.title));
        }
        let week = day.week_start();
        plans.entry(week).or_insert_with(|| {
            let mut wp = WeekPlan::default();
            for s in sessions_between(&conn, day, week.shift(6)).unwrap().iter().filter(|s| !s.deleted && !s.skipped) {
                wp.tss += s.target_tss;
                if matches!(s.role, Role::Key) {
                    wp.keys.push(kind_label(&s.kind));
                }
                if matches!(s.role, Role::Long) && wp.long.is_none() {
                    wp.long = Some(s.title.clone());
                }
            }
            wp
        });
        let rec = recs.entry(day).or_default();
        if extra_done.is_some_and(|w| w != week) {
            extra_done = None;
        }
        for s in &sessions {
            // A test or the race itself is not skipped.
            let ridable = !matches!(s.kind, SessionKind::Event);
            if !ridable {
                continue;
            }
            planned_rides += 1;
            if mode == Mode::Missed && (planned_rides.is_multiple_of(5) || week == mid_week) {
                continue;
            }
            let tss = if mode == Mode::Extra { s.target_tss * 1.2 } else { s.target_tss };
            let secs = s.duration_min * 60;
            let sport = if matches!(s.kind, SessionKind::GroupRide { .. }) { Sport::Cycling } else { Sport::IndoorCycling };
            let a = ride(sport, &s.title, day_ms(day, 18), secs, tss, Some(&s.kind));
            rec.ridden_tss += tss;
            rec.ridden_s += secs;
            storage::put(&conn, &a).unwrap();
        }
        if mode == Mode::Extra && sessions.is_empty() && extra_done.is_none() {
            let secs = 90 * 60;
            let tss = 1.5 * 0.65 * 0.65 * 100.0;
            let a = ride(Sport::Cycling, "Easy outdoor ride", day_ms(day, 17), secs, tss, None);
            rec.ridden_tss += tss;
            rec.ridden_s += secs;
            storage::put(&conn, &a).unwrap();
            extra_done = Some(week);
        }
        day = day.shift(1);
    }

    // CTL/ATL over the whole history, the simulated rides included.
    let acts = storage::list::<Activity>(&conn).unwrap();
    let first = acts.iter().map(|a| Day::of_ms(a.start_time, TZ)).min().unwrap_or(start);
    let series: Vec<Fitness> = fitness_series(&daily_loads(&acts, TZ, first, last), 0.0, 0.0);
    let at = |d: Day| series[d.since(first) as usize];
    // Form % going into `d`: that day's TSB over the CTL of the day before.
    let going_in = |d: Day| {
        let f = at(d);
        let ctl_before = if d > first { at(d.shift(-1)).ctl } else { 0.0 };
        form_pct(f.tsb, ctl_before)
    };

    println!("mode {}", match mode { Mode::AsPlanned => "asplanned", Mode::Missed => "missed", Mode::Extra => "extra" });
    println!("start {start}, last day {last}");
    println!("week start  was       phase     plan  ride   hrs   CTL   ATL   TSB  Form%  minForm%  keys / long ride");
    let mut week_start = start.week_start();
    while week_start <= last {
        let end = week_start.shift(6).min(last);
        let days: Vec<Day> = (week_start.max(start).0..=end.0).map(Day).collect();
        let r: Vec<&DayRec> = days.iter().filter_map(|d| recs.get(d)).collect();
        let wp = plans.get(&week_start).cloned().unwrap_or_default();
        let planned = wp.tss;
        let ridden: f64 = r.iter().map(|x| x.ridden_tss).sum();
        let hours = f64::from(r.iter().map(|x| x.ridden_s).sum::<u32>()) / 3600.0;
        let keys = wp.keys;
        let long = wp.long.unwrap_or_else(|| "-".into());
        let phase = plan_phase(&conn, week_start);
        let was = before.week_of(week_start).map_or_else(|| "-".into(), |w| format!("{:?}", w.phase));
        let f = at(end);
        let min_form = days.iter().map(|d| going_in(*d)).fold(f64::INFINITY, f64::min);
        println!(
            "{week_start}  {was:<8}  {phase:<8} {planned:5.0} {ridden:5.0} {hours:5.1} {:5.1} {:5.1} {:5.1} {:6.1} {min_form:8.1}  {} / {long}",
            f.ctl,
            f.atl,
            f.ctl - f.atl,
            form_pct(f.ctl - f.atl, f.ctl),
            keys.join(","),
        );
        if let Some(l) = lifts.get(&week_start) {
            println!("            {}", l.join(", "));
        }
        week_start = week_start.shift(7);
    }
    let race = at(last);
    let all: Vec<f64> = (start.0..last.0).map(|d| going_in(Day(d))).collect();
    let under = |t: f64| all.iter().filter(|x| **x < t).count();
    println!("days going in under -30 %: {}, under -35 %: {}, min {:.1} %", under(-30.0), under(-35.0), all.iter().copied().fold(f64::INFINITY, f64::min));
    println!("race day {last}: CTL {:.1}, TSB {:.1}, Form {:.1} %", at(last.shift(-1)).ctl, race.tsb, going_in(last));
    println!("tired weeks (first day seen): {}", tired.values().map(|d| d.to_string()).collect::<Vec<_>>().join(", "));
    println!("days eased by the plan: {}", eased.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", "));
    drop(conn);
    let _ = std::fs::remove_dir_all(dir);
}

fn plan_phase(conn: &rusqlite::Connection, week: Day) -> String {
    active_plan(conn)
        .ok()
        .flatten()
        .and_then(|p| p.week_of(week).map(|w| format!("{:?}", w.phase)))
        .unwrap_or_else(|| "-".into())
}
