//! Goals for the last 7 days, the month and the year (D-68), record `settings/goals`.
//!
//! Distance, time and climbing count rides only, like Totals › Cycling; load counts every activity,
//! like the fitness it builds. Pure, computed on the fly from the activity list.

use serde::{Deserialize, Serialize};

use super::day::Day;
use super::stats::{SportFilter, Totals};
use crate::activity::Activity;

/// One period's targets; `None` (or ≤ 0) = no goal.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Targets {
    pub distance_km: Option<f64>,
    pub hours: Option<f64>,
    pub ascent_m: Option<f64>,
    pub tss: Option<f64>,
}

/// Stored as `settings/goals`. The weekly targets keep the flat fields of older versions.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goals {
    pub updated_at: i64,
    #[serde(default)]
    pub weekly_distance_km: Option<f64>,
    #[serde(default)]
    pub weekly_hours: Option<f64>,
    #[serde(default)]
    pub weekly_ascent_m: Option<f64>,
    #[serde(default)]
    pub weekly_tss: Option<f64>,
    #[serde(default)]
    pub monthly: Targets,
    #[serde(default)]
    pub yearly: Targets,
}

impl Goals {
    pub fn targets(&self, period: GoalPeriod) -> Targets {
        match period {
            GoalPeriod::Week => Targets {
                distance_km: self.weekly_distance_km,
                hours: self.weekly_hours,
                ascent_m: self.weekly_ascent_m,
                tss: self.weekly_tss,
            },
            GoalPeriod::Month => self.monthly,
            GoalPeriod::Year => self.yearly,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalPeriod {
    /// The last 7 days, today included.
    Week,
    /// The calendar month and year under way.
    Month,
    Year,
}

impl GoalPeriod {
    pub const ALL: [GoalPeriod; 3] = [GoalPeriod::Week, GoalPeriod::Month, GoalPeriod::Year];

    /// First and last day.
    fn span(self, today: Day) -> (Day, Day) {
        let (y, m, _) = today.ymd();
        let first = |y: i32, m: u32| Day::from_ymd(y, m, 1).expect("the 1st exists");
        match self {
            GoalPeriod::Week => (today.shift(-6), today),
            GoalPeriod::Month => {
                let next = if m == 12 { first(y + 1, 1) } else { first(y, m + 1) };
                (first(y, m), next.shift(-1))
            }
            GoalPeriod::Year => (first(y, 1), first(y + 1, 1).shift(-1)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalKind {
    /// km
    Distance,
    /// hours (moving time)
    Time,
    /// m, outdoors
    Ascent,
    /// load (TSS / hrTSS)
    Tss,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PaceStatus {
    Ahead,
    OnPace,
    Behind,
}

/// Where a month's or a year's goal stands against the same amount every day.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalPace {
    /// What an even pace would have done by last night: today still counts for the rider.
    pub expected: f64,
    pub status: PaceStatus,
    /// Today included.
    pub days_left: u32,
    /// What each week left needs; `None` once reached, or with less than a week to go.
    pub per_week: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalProgress {
    pub period: GoalPeriod,
    pub kind: GoalKind,
    pub target: f64,
    pub done: f64,
    /// `done / target × 100`, not capped (over 100 when exceeded).
    pub pct: f64,
    /// `None` for the last 7 days, which have no end to be late for.
    pub pace: Option<GoalPace>,
}

/// Within this share of the target (or one day's worth), a goal is on pace: rides come in lumps.
const ON_PACE: f64 = 0.02;

fn pace(target: f64, done: f64, (first, last): (Day, Day), today: Day) -> GoalPace {
    let days = f64::from(last.since(first) + 1);
    let expected = target * f64::from(today.since(first)) / days;
    let slack = target * ON_PACE.max(1.0 / days);
    let days_left = last.since(today) + 1;
    let left = target - done;
    GoalPace {
        expected,
        status: if done >= target || done > expected + slack {
            PaceStatus::Ahead
        } else if done < expected - slack {
            PaceStatus::Behind
        } else {
            PaceStatus::OnPace
        },
        days_left: days_left as u32,
        per_week: (left > 0.0 && days_left >= 7).then(|| left / f64::from(days_left) * 7.0),
    }
}

/// Progress on each goal set, by period (7 days, month, year), then distance, time, climbing, load.
/// Deleted activities and those after `today` don't count.
pub fn goal_progress(goals: &Goals, acts: &[Activity], tz_offset_min: i32, today: Day) -> Vec<GoalProgress> {
    let set = |t: Option<f64>| t.filter(|t| t.is_finite() && *t > 0.0);
    let mut out = Vec::new();
    for period in GoalPeriod::ALL {
        let t = goals.targets(period);
        let targets = [
            (GoalKind::Distance, set(t.distance_km)),
            (GoalKind::Time, set(t.hours)),
            (GoalKind::Ascent, set(t.ascent_m)),
            (GoalKind::Tss, set(t.tss)),
        ];
        if targets.iter().all(|(_, t)| t.is_none()) {
            continue;
        }
        let span = period.span(today);
        let (mut rides, mut load) = (Totals::default(), 0.0);
        for a in acts.iter().filter(|a| !a.deleted) {
            let day = Day::of_ms(a.start_time, tz_offset_min);
            if day < span.0 || day > today {
                continue;
            }
            load += a.load().unwrap_or(0.0);
            if SportFilter::Cycling.matches(a.sport) {
                rides.add(a);
            }
        }
        out.extend(targets.into_iter().filter_map(|(kind, target)| {
            let target = target?;
            let done = match kind {
                GoalKind::Distance => rides.distance_m / 1000.0,
                GoalKind::Time => rides.moving_s as f64 / 3600.0,
                GoalKind::Ascent => rides.ascent_m,
                GoalKind::Tss => load,
            };
            Some(GoalProgress {
                period,
                kind,
                target,
                done,
                pct: done / target * 100.0,
                pace: (period != GoalPeriod::Week).then(|| pace(target, done, span, today)),
            })
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::ride::RideAnalysis;
    use crate::analytics::testutil::{act, close, d};

    fn ride(id: &str, day: &str, sport: Sport, km: f64) -> Activity {
        let mut a = act(id, d(day), Some(50.0), 3600);
        a.sport = sport;
        a.distance_m = Some(km * 1000.0);
        a.analysis = Some(RideAnalysis { ascent_m: Some(300.0), ..Default::default() });
        a
    }

    fn km(target: f64) -> Targets {
        Targets { distance_km: Some(target), ..Default::default() }
    }

    #[test]
    fn periods_and_what_counts() {
        let acts = [
            ride("last-year", "2025-12-31", Sport::Cycling, 1000.0),
            ride("january", "2026-01-01", Sport::Cycling, 100.0),
            ride("eight-days-ago", "2026-06-07", Sport::GravelCycling, 40.0),
            ride("today", "2026-06-15", Sport::IndoorCycling, 30.0),
            ride("run", "2026-06-15", Sport::Running, 10.0),
            ride("tomorrow", "2026-06-16", Sport::Cycling, 500.0),
        ];
        let all = Targets { distance_km: Some(200.0), hours: Some(4.0), ascent_m: Some(600.0), tss: Some(400.0) };
        let goals = Goals { weekly_distance_km: Some(60.0), weekly_tss: Some(200.0), monthly: km(100.0), yearly: all, ..Default::default() };
        let p = goal_progress(&goals, &acts, 0, d("2026-06-15"));
        let got: Vec<_> = p.iter().map(|g| (g.period, g.kind, g.done, g.pct)).collect();
        assert_eq!(
            got,
            [
                (GoalPeriod::Week, GoalKind::Distance, 30.0, 50.0),
                // the run counts as load only
                (GoalPeriod::Week, GoalKind::Tss, 100.0, 50.0),
                (GoalPeriod::Month, GoalKind::Distance, 70.0, 70.0),
                (GoalPeriod::Year, GoalKind::Distance, 170.0, 85.0),
                (GoalPeriod::Year, GoalKind::Time, 3.0, 75.0),
                // none indoors
                (GoalPeriod::Year, GoalKind::Ascent, 600.0, 100.0),
                (GoalPeriod::Year, GoalKind::Tss, 200.0, 50.0),
            ]
        );
        assert!(p.iter().all(|g| g.pace.is_some() == (g.period != GoalPeriod::Week)));
    }

    #[test]
    fn unset_goals_are_skipped_and_exceeding_is_not_capped() {
        let acts = [ride("a", "2026-06-15", Sport::Cycling, 50.0)];
        let goals = Goals { weekly_hours: Some(0.0), monthly: km(20.0), yearly: km(f64::NAN), ..Default::default() };
        let p = goal_progress(&goals, &acts, 0, d("2026-06-15"));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].pct, 250.0);
        assert!(goal_progress(&Goals::default(), &acts, 0, d("2026-06-15")).is_empty());
    }

    #[test]
    fn pace_against_the_same_amount_every_day() {
        // 11 days into a 30-day month of 300 km: 100 km by last night, 20 days left.
        let at = |done: f64| {
            let acts = [ride("a", "2026-06-01", Sport::Cycling, done)];
            goal_progress(&Goals { monthly: km(300.0), ..Default::default() }, &acts, 0, d("2026-06-11"))[0].pace.unwrap()
        };
        let p = at(60.0);
        assert!(close(p.expected, 100.0, 1e-9));
        assert_eq!((p.status, p.days_left), (PaceStatus::Behind, 20));
        assert!(close(p.per_week.unwrap(), 84.0, 1e-9));
        // one day's share either way is on pace
        assert_eq!([at(91.0), at(109.0), at(112.0)].map(|p| p.status), [PaceStatus::OnPace, PaceStatus::OnPace, PaceStatus::Ahead]);
        assert_eq!((at(300.0).status, at(300.0).per_week), (PaceStatus::Ahead, None));
    }

    #[test]
    fn the_ends_of_a_period() {
        let one = |today: &str, targets: fn(Targets) -> Goals| {
            goal_progress(&targets(km(365.0)), &[], 0, d(today))[0].pace.unwrap()
        };
        let year = |t| Goals { yearly: t, ..Default::default() };
        let month = |t| Goals { monthly: t, ..Default::default() };
        // The first day is never late, the last one still counts.
        let first = one("2026-01-01", year);
        assert_eq!((first.expected, first.status, first.days_left), (0.0, PaceStatus::OnPace, 365));
        let last = one("2026-12-31", year);
        assert_eq!((last.expected.round(), last.days_left, last.per_week), (364.0, 1, None));
        assert_eq!(one("2028-02-10", month).days_left, 20, "a leap February");
        assert_eq!(one("2026-12-25", month).days_left, 7);
    }

    #[test]
    fn serde_shape() {
        // A record of an older version, weekly goals only.
        let g: Goals = serde_json::from_str(r#"{"updatedAt": 2, "weeklyHours": 6}"#).unwrap();
        assert_eq!(g, Goals { updated_at: 2, weekly_hours: Some(6.0), ..Default::default() });
        let g: Goals = serde_json::from_str(r#"{"updatedAt": 2, "yearly": {"ascentM": 90000}}"#).unwrap();
        let v = serde_json::to_value(goal_progress(&g, &[], 0, d("2026-06-15"))).unwrap();
        assert_eq!((&v[0]["period"], &v[0]["kind"]), (&"year".into(), &"ascent".into()));
        assert_eq!(v[0]["pace"]["status"], "behind");
        assert!(v[0]["pace"].get("perWeek").is_some() && v[0]["pace"].get("daysLeft").is_some());
    }
}
