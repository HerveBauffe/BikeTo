//! Everything the Dashboard screen shows, computed on the fly from the activity
//! list (D-33). Pure: `today` and the UTC offset (`tz_offset_min`, minutes EAST
//! of UTC, see [`Day::of_ms`]) come from the caller.

use serde::{Deserialize, Serialize};

use super::day::Day;
use super::goals::{GoalProgress, Goals, goal_progress};
use super::insight::{Insight, insights};
use super::load::{
    DayLoad, Fitness, FormBand, RestDays, daily_loads, fitness_series, form_pct, monotony,
    rest_days, strain,
};
use super::polarization::{Polarization, polarization};
use super::power::{CpModel, CurvePoint, critical_power, power_curve};
use crate::activity::Activity;

/// The fewest weeks in [`Dashboard::weeks`].
pub const WEEKS: usize = 12;
/// The daily series covers at least this many days, when that many are asked for.
pub const MIN_RANGE_DAYS: i32 = 42;
/// Days of the polarization window.
pub const POLARIZATION_DAYS: i32 = 28;
/// Days of the recent power curve and CP model.
pub const CURVE_RECENT_DAYS: i32 = 90;
/// Days of the power radar's recent shape: eight weeks (D-66).
pub const RADAR_DAYS: i32 = 56;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormNow {
    /// CTL and ATL at the end of today (today's rides included).
    pub ctl: f64,
    pub atl: f64,
    /// Form going into today (yesterday's CTL − ATL).
    pub tsb: f64,
    /// Form % going into today: `tsb` as a share of that day's CTL (floored at 20).
    pub form_pct: f64,
    pub band: FormBand,
    /// CTL today − CTL 7 days ago.
    pub ramp_per_week: f64,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekSummary {
    /// Monday.
    pub start: Day,
    pub load: f64,
    pub moving_s: u32,
    pub distance_m: f64,
    pub activities: u32,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub today: Day,
    /// The last `range_days` days up to today (zeros before the first activity);
    /// empty when there is no activity up to today.
    pub fitness: Vec<Fitness>,
    /// `None` when there is no activity up to today.
    pub form: Option<FormNow>,
    /// The ISO weeks (Monday start) of the displayed range, 12 at least, oldest first; the
    /// current week is partial.
    pub weeks: Vec<WeekSummary>,
    pub monotony: Option<f64>,
    pub strain: Option<f64>,
    /// Rest days; `daysSinceLast` only looks from the first activity on (`None`
    /// when no rest day since then).
    pub rest: RestDays,
    /// Last 28 days.
    pub polarization: Polarization,
    /// All-time power curve.
    pub curve: Vec<CurvePoint>,
    /// Power curve of the last 90 days (local days, today included).
    pub curve90: Vec<CurvePoint>,
    /// Power curve of the last 56 days (local days, today included).
    pub curve56: Vec<CurvePoint>,
    /// CP model from `curve90`.
    pub cp: Option<CpModel>,
    pub goals: Vec<GoalProgress>,
    /// The day of each activity in the displayed range without any load, oldest first
    /// (a day comes twice for two of them).
    pub missing_days: Vec<Day>,
    /// Each load metric against its optimal range (D-57), one per [`Metric`](super::insight::Metric), in order.
    pub insights: Vec<Insight>,
}

/// Assemble the dashboard. Deleted activities and activities after `today` are
/// ignored. CTL/ATL start from 0 on the first activity day, whatever the range;
/// `range_days` (at least 1) only trims `fitness`, `weeks` and
/// `missing_days`. A range reaching back before the first activity starts there, or
/// [`MIN_RANGE_DAYS`] ago if that is earlier.
pub fn dashboard(
    acts: &[Activity],
    goals: &Goals,
    tz_offset_min: i32,
    today: Day,
    range_days: u32,
) -> Dashboard {
    let first = acts
        .iter()
        .filter(|a| !a.deleted)
        .map(|a| Day::of_ms(a.start_time, tz_offset_min))
        .filter(|d| *d <= today)
        .min();
    let known = first.map_or(0, |f| today.since(f) + 1);
    let range = (range_days.clamp(1, 100_000) as i32).min(known.max(MIN_RANGE_DAYS));
    // Enough days for every window; before the first activity the loads are 0, so
    // CTL/ATL stay at 0 there and starting earlier changes nothing.
    let first_week = today
        .shift(1 - range)
        .week_start()
        .min(today.week_start().shift(-7 * (WEEKS as i32 - 1)));
    let window_start = first_week.min(today.shift(-27));
    let start = first.map_or(window_start, |f| f.min(window_start));
    let days = daily_loads(acts, tz_offset_min, start, today);
    let last = |n: i32| -> &[DayLoad] { &days[days.len() - (n as usize).min(days.len())..] };

    let (fitness, form) = if first.is_some() {
        let series = fitness_series(&days, 0.0, 0.0);
        let now = *series.last().expect("days is never empty");
        let week_ago = series.len().checked_sub(8).map_or(0.0, |i| series[i].ctl);
        let ctl_before = series.len().checked_sub(2).map_or(0.0, |i| series[i].ctl);
        let pct = form_pct(now.tsb, ctl_before);
        let form = FormNow {
            ctl: now.ctl,
            atl: now.atl,
            tsb: now.tsb,
            form_pct: pct,
            band: FormBand::of(pct),
            ramp_per_week: now.ctl - week_ago,
        };
        let shown = series[series.len() - (range as usize).min(series.len())..].to_vec();
        (shown, Some(form))
    } else {
        (Vec::new(), None)
    };

    let weeks = days[first_week.since(start) as usize..]
        .chunks(7)
        .map(|week| {
            let mut s = WeekSummary {
                start: week[0].date,
                load: 0.0,
                moving_s: 0,
                distance_m: 0.0,
                activities: 0,
            };
            for d in week {
                s.load += d.load;
                s.moving_s += d.moving_s;
                s.distance_m += d.distance_m;
                s.activities += d.activities;
            }
            s
        })
        .collect();

    let since90 = today.shift(1 - CURVE_RECENT_DAYS).start_ms(tz_offset_min);
    let curve90 = power_curve(acts, Some(since90));
    let cp = critical_power(&curve90);

    let mut db = Dashboard {
        today,
        fitness,
        weeks,
        monotony: monotony(last(7)),
        strain: strain(last(7)),
        rest: RestDays {
            // Count from the first activity only, so the result does not depend on the range.
            days_since_last: rest_days(&days[first.map_or(0, |f| f.since(start) as usize)..])
                .days_since_last,
            ..rest_days(&days)
        },
        polarization: polarization(
            acts,
            tz_offset_min,
            today.shift(1 - POLARIZATION_DAYS),
            today,
        ),
        curve: power_curve(acts, None),
        curve90,
        curve56: power_curve(acts, Some(today.shift(1 - RADAR_DAYS).start_ms(tz_offset_min))),
        cp,
        goals: goal_progress(goals, acts, tz_offset_min, today),
        missing_days: last(range)
            .iter()
            .flat_map(|d| std::iter::repeat_n(d.date, d.missing_load as usize))
            .collect(),
        form,
        insights: Vec::new(),
    };
    db.insights = insights(&db, &days);
    db
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::load::smoothing;
    use crate::analytics::ride::RideAnalysis;
    use crate::analytics::testutil::{act, bests, close, d};

    fn today() -> Day {
        d("2026-11-21")
    }

    /// The dashboard of [`today`], without goals, in UTC.
    fn dash(acts: &[Activity], days: u32) -> Dashboard {
        dashboard(acts, &Goals::default(), 0, today(), days)
    }

    #[test]
    fn empty() {
        let today = today();
        let db = dashboard(&[], &Goals::default(), 60, today, 42);
        assert_eq!(db.today, today);
        assert!(db.fitness.is_empty());
        assert_eq!(db.form, None);
        assert_eq!(db.weeks.len(), WEEKS);
        assert_eq!(db.weeks[WEEKS - 1].start, d("2026-11-16"));
        assert_eq!(db.weeks[0].start, d("2026-08-31"));
        assert!(db.weeks.iter().all(|w| w.activities == 0));
        assert_eq!((db.monotony, db.strain), (None, None));
        assert_eq!(db.rest.last7, 7);
        assert_eq!(db.rest.last28, 28);
        assert_eq!(db.rest.days_since_last, Some(0));
        assert_eq!(db.polarization.index, None);
        assert!(db.curve.is_empty() && db.curve90.is_empty() && db.cp.is_none());
        assert!(db.goals.is_empty());
        assert!(db.missing_days.is_empty());
        // Deleted only = empty.
        let mut a = act("a", today, Some(50.0), 3600);
        a.deleted = true;
        assert_eq!(dash(&[a], 42).form, None);
    }

    #[test]
    fn one_ride_today() {
        let today = today();
        let acts = [act("a", today, Some(100.0), 3600)];
        let db = dash(&acts, 42);
        assert_eq!(db.fitness.len(), 42);
        assert_eq!(db.fitness.last().unwrap().date, today);
        assert!(
            db.fitness[..41]
                .iter()
                .all(|f| f.ctl == 0.0 && f.load == 0.0)
        );
        let form = db.form.unwrap();
        assert!(close(form.ctl, 100.0 * smoothing(42.0), 1e-9));
        assert!(close(form.atl, 100.0 * smoothing(7.0), 1e-9));
        assert_eq!(form.tsb, 0.0);
        assert_eq!(form.band, FormBand::Neutral);
        assert_eq!(form.form_pct, 0.0);
        assert!(close(form.ramp_per_week, form.ctl, 1e-12));
        assert_eq!(db.weeks[WEEKS - 1].activities, 1);
        assert_eq!(db.weeks[WEEKS - 1].load, 100.0);
        assert_eq!(db.rest.last7, 6);
        assert_eq!(db.rest.days_since_last, None); // counted from the first activity
        assert_eq!(db.goals, vec![]);
    }

    #[test]
    fn computed_from_first_activity_regardless_of_range() {
        let today = today();
        // A ride every day for 100 days.
        let acts: Vec<_> = (0..100)
            .map(|i| act(&format!("a{i}"), today.shift(-i), Some(60.0), 3600))
            .collect();
        let short = dash(&acts, 7);
        let long = dash(&acts, 365);
        assert_eq!(short.fitness.len(), 7);
        // The whole history and no empty years before it.
        assert_eq!(long.fitness.len(), 100);
        assert_eq!(long.fitness[0].date, today.shift(-99));
        let all = dash(&acts, 100_000);
        assert_eq!(all.fitness, long.fitness);
        // The weeks follow the range: twelve, or back to the first ride's.
        assert_eq!((short.weeks.len(), all.weeks.len()), (WEEKS, 15));
        assert_eq!(all.weeks[0].start, today.shift(-99).week_start());
        assert_eq!(all.weeks.iter().map(|w| w.activities).sum::<u32>(), 100);
        assert_eq!(all.weeks[15 - WEEKS..], short.weeks[..]);
        assert_eq!(short.fitness.last(), long.fitness.last());
        assert_eq!(short.form, long.form);
        // 100 days at 60: CTL = 60 × (1 − (1 − k)^100).
        let k = smoothing(42.0);
        assert!(close(
            short.form.unwrap().ctl,
            60.0 * (1.0 - (1.0 - k).powi(100)),
            1e-9
        ));
        // A steady daily ride: Form going into today is slightly negative.
        let f = short.form.unwrap();
        assert!(f.form_pct < 0.0 && f.band == FormBand::of(f.form_pct));
        assert_eq!(short.monotony, None); // same load every day
        assert_eq!(
            short.rest,
            RestDays {
                last7: 0,
                last28: 0,
                days_since_last: None
            }
        );
        assert_eq!(long.rest, short.rest);
        assert_eq!(
            short.weeks.iter().map(|w| w.activities).sum::<u32>(),
            7 * 11 + 6
        );
    }

    #[test]
    fn gaps_future_and_missing_load() {
        let acts = [
            act("old", d("2026-01-10"), Some(80.0), 3600),
            act("noload", d("2026-11-20"), None, 3600),
            act("future", d("2026-11-25"), Some(500.0), 3600),
            act("noload-old", d("2026-03-01"), None, 3600),
        ];
        let db = dash(&acts, 42);
        // The January ride has fully decayed but is still the series start.
        let f = db.form.unwrap();
        assert!(f.ctl > 0.0 && f.ctl < 0.01);
        assert_eq!(db.missing_days, [d("2026-11-20")]);
        assert_eq!(
            dash(&acts, 100_000).missing_days,
            [d("2026-03-01"), d("2026-11-20")]
        );
        assert!(db.fitness.iter().all(|x| x.load == 0.0));
        // The future ride is ignored everywhere.
        assert_eq!(db.weeks.iter().map(|w| w.activities).sum::<u32>(), 1);
    }

    #[test]
    fn tz_offset_moves_a_ride_to_today() {
        // Ride at 23:30 UTC on the 20th: the 21st in Paris.
        let today = today();
        let mut a = act("a", today, Some(100.0), 3600);
        a.start_time = d("2026-11-20").start_ms(0) + 23 * 3_600_000 + 1_800_000;
        let acts = [a];
        let utc = dash(&acts, 7);
        let paris = dashboard(&acts, &Goals::default(), 60, today, 7);
        assert_eq!(utc.fitness[5].load, 100.0);
        assert_eq!(paris.fitness[6].load, 100.0);
        assert_eq!(paris.form.unwrap().tsb, 0.0);
        assert!(utc.form.unwrap().tsb < 0.0); // yesterday's ride: ATL > CTL going into today
    }

    #[test]
    fn curves_goals_polarization() {
        let today = today();
        let with = |id: &str, day: Day, points: &[(u32, f64)], seiler: [u32; 3]| {
            let mut a = act(id, day, Some(50.0), 3600);
            a.distance_m = Some(30_000.0);
            a.analysis = Some(RideAnalysis {
                seiler_s: Some(seiler),
                ..bests(points)
            });
            a
        };
        let cp = |t: u32| 250.0 + 20_000.0 / f64::from(t);
        let acts = [
            with(
                "old",
                today.shift(-200),
                &[(180, 999.0), (300, 999.0), (600, 999.0)],
                [0, 1000, 0],
            ),
            with(
                "recent",
                today.shift(-10),
                &[
                    (180, cp(180)),
                    (300, cp(300)),
                    (600, cp(600)),
                    (1200, cp(1200)),
                ],
                [800, 50, 150],
            ),
            with("edge", today.shift(-89), &[(5, 900.0)], [0; 3]),
            with("outside", today.shift(-90), &[(5, 1000.0)], [0; 3]),
        ];
        let goals = Goals {
            weekly_distance_km: Some(60.0),
            ..Default::default()
        };
        let db = dashboard(&acts, &goals, 0, today, 42);
        let best = |curve: &[CurvePoint], t: u32| {
            let p = curve.iter().find(|p| p.duration_s == t).unwrap();
            (p.watts, p.activity_id.clone())
        };
        assert_eq!(best(&db.curve, 300), (999.0, "old".into()));
        assert_eq!(best(&db.curve, 5), (1000.0, "outside".into()));
        assert_eq!(best(&db.curve90, 5), (900.0, "edge".into()));
        let m = db.cp.unwrap();
        assert!(close(m.cp_w, 250.0, 1e-6));
        let two = [with("in", today.shift(-55), &[(5, 700.0)], [0; 3]), with("out", today.shift(-56), &[(5, 800.0)], [0; 3])];
        let db56 = dashboard(&two, &goals, 0, today, 42).curve56;
        assert_eq!(best(&db56, 5), (700.0, "in".into()), "eight weeks, today included");
        // Polarization: last 28 days only.
        assert_eq!(db.polarization.seconds, [800, 50, 150]);
        // Goals: no ride in the last 7 days.
        assert_eq!(db.goals.len(), 1);
        assert_eq!(db.goals[0].done, 0.0);
    }

    #[test]
    fn dashboard_carries_five_insights() {
        use crate::analytics::insight::{Metric, Status};
        let today = today();
        let order = [
            Metric::Form,
            Metric::Ramp,
            Metric::Monotony,
            Metric::Strain,
            Metric::RestDays,
        ];
        let metrics = |db: &Dashboard| db.insights.iter().map(|i| i.metric).collect::<Vec<_>>();
        // Nothing yet: values missing, no verdict (rest days always count).
        let db = dash(&[], 42);
        assert_eq!(metrics(&db), order);
        assert!(
            db.insights[..4]
                .iter()
                .all(|i| i.value.is_none() && i.status.is_none())
        );
        // Three weeks of riding: strain has a value but no reference yet.
        let ride = |i: i32| act(&format!("a{i}"), today.shift(-2 * i), Some(60.0), 3600);
        let acts: Vec<_> = (0..10).map(ride).collect();
        let db = dash(&acts, 7);
        assert_eq!(metrics(&db), order);
        let form = db.form.unwrap();
        assert_eq!(db.insights[0].value, Some(form.tsb));
        assert_eq!(db.insights[1].value, Some(form.ramp_per_week));
        assert_eq!(db.insights[2].value, db.monotony);
        assert_eq!(db.insights[3].value, db.strain);
        assert_eq!(
            (db.insights[3].reference, db.insights[3].status),
            (None, None)
        );
        assert_eq!(db.insights[4].value, Some(3.0));
        assert_eq!(db.insights[4].status, Some(Status::Low));
        // Enough history: strain gets its reference and status, whatever the range.
        let acts: Vec<_> = (0..42).map(ride).collect();
        let db = dash(&acts, 7);
        assert!(db.insights[3].reference.unwrap() > 0.0);
        assert!(db.insights.iter().all(|i| i.status.is_some()));
        let v = serde_json::to_value(db.insights[4]).unwrap();
        assert_eq!(
            (&v["metric"], &v["status"]),
            (&"restDays".into(), &"low".into())
        );
    }

    #[test]
    fn serde_shape() {
        let db = dash(&[act("a", today(), Some(50.0), 3600)], 3);
        let v = serde_json::to_value(&db).unwrap();
        assert_eq!(v["today"], "2026-11-21");
        assert_eq!(v["fitness"][2]["date"], "2026-11-21");
        for key in ["ctl", "atl", "tsb", "formPct", "band", "rampPerWeek"] {
            assert!(v["form"].get(key).is_some(), "form.{key}");
        }
        assert_eq!(v["weeks"][11]["start"], "2026-11-16");
        assert!(v["weeks"][11].get("movingS").is_some());
        assert!(v["rest"].get("daysSinceLast").is_some());
        #[rustfmt::skip]
        let keys = ["monotony", "strain", "polarization", "curve", "curve90", "curve56", "cp", "goals", "missingDays"];
        for key in keys {
            assert!(v.get(key).is_some(), "{key}");
        }
        assert_eq!(v["polarization"]["model"], "other");
    }
}
