//! Training totals per week, month and year (D-58). Pure, computed on the fly
//! from the activity list. Every activity counts on its own local day.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::day::Day;
use crate::activity::{Activity, Sport};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SportFilter {
    /// The whole cycling family.
    Cycling,
    Outdoor,
    Indoor,
    Running,
    Walking,
    All,
}

impl SportFilter {
    pub const ALL: [SportFilter; 6] = [
        SportFilter::Cycling,
        SportFilter::Outdoor,
        SportFilter::Indoor,
        SportFilter::Running,
        SportFilter::Walking,
        SportFilter::All,
    ];

    pub fn matches(self, sport: Sport) -> bool {
        match self {
            SportFilter::Cycling => sport.is_cycling(),
            SportFilter::Outdoor => sport.is_outdoor_cycling(),
            SportFilter::Indoor => sport == Sport::IndoorCycling,
            SportFilter::Running => sport == Sport::Running,
            SportFilter::Walking => sport == Sport::Walking,
            SportFilter::All => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub moving_s: u64,
    pub distance_m: f64,
    /// Outdoor climbing: indoor rides add none, even a virtual climb.
    pub ascent_m: f64,
    pub count: u32,
}

impl Totals {
    pub(super) fn add(&mut self, a: &Activity) {
        let metres = |v: Option<f64>| v.filter(|m| m.is_finite() && *m > 0.0).unwrap_or(0.0);
        self.moving_s += u64::from(a.moving_s);
        self.distance_m += metres(a.distance_m);
        if a.sport != Sport::IndoorCycling {
            self.ascent_m += metres(a.analysis.as_ref().and_then(|x| x.ascent_m));
        }
        self.count += 1;
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekTotal {
    /// Monday.
    pub start: Day,
    pub totals: Totals,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthTotal {
    pub year: i32,
    /// 1–12.
    pub month: u8,
    pub totals: Totals,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YearRow {
    pub year: i32,
    pub totals: Totals,
    /// The year before, up to the same date when `to_date`; `None` without any
    /// activity that year.
    pub previous: Option<Totals>,
    /// The current year, still running.
    pub to_date: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YearCurve {
    pub year: i32,
    /// (day of the year 1–366, cumulative totals): day 1, then each day with an activity.
    pub points: Vec<(u16, Totals)>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// The filters with at least one activity, whatever filter was asked for.
    pub filters: Vec<SportFilter>,
    /// Every week from the first activity's to today's, oldest first.
    pub weeks: Vec<WeekTotal>,
    /// Every month of every year with data, oldest first; the current year up to this month.
    pub months: Vec<MonthTotal>,
    /// Years with data, newest first.
    pub years: Vec<YearRow>,
    /// As `years`.
    pub curves: Vec<YearCurve>,
}

/// Day of the year, from 1.
fn year_day(day: Day) -> u16 {
    let first = Day::from_ymd(day.year(), 1, 1).expect("1 January exists");
    (day.since(first) + 1) as u16
}

/// Every series for the activities of `filter` up to `today`. Deleted
/// activities are ignored.
pub fn stats(acts: &[Activity], filter: SportFilter, tz_offset_min: i32, today: Day) -> Stats {
    let mut all: Vec<(Day, &Activity)> = acts
        .iter()
        .filter(|a| !a.deleted)
        .map(|a| (Day::of_ms(a.start_time, tz_offset_min), a))
        .filter(|(day, _)| *day <= today)
        .collect();
    all.sort_by_key(|(day, _)| *day);

    let filters = SportFilter::ALL
        .into_iter()
        .filter(|f| all.iter().any(|(_, a)| f.matches(a.sport)))
        .collect();
    all.retain(|(_, a)| filter.matches(a.sport));
    let Some(&(first, _)) = all.first() else {
        return Stats {
            filters,
            ..Default::default()
        };
    };

    let (this_year, this_month, this_day) = today.ymd();
    let first_week = first.week_start();
    let mut weeks: Vec<WeekTotal> = (0..=today.since(first_week) / 7)
        .map(|w| WeekTotal {
            start: first_week.shift(7 * w),
            totals: Totals::default(),
        })
        .collect();

    #[derive(Default)]
    struct Year {
        totals: Totals,
        /// Up to today's date in that year.
        to_date: Totals,
        months: [Totals; 12],
        points: Vec<(u16, Totals)>,
    }
    let mut years: BTreeMap<i32, Year> = BTreeMap::new();
    for (day, a) in &all {
        weeks[(day.since(first_week) / 7) as usize].totals.add(a);
        let (y, m, d) = day.ymd();
        let year = years.entry(y).or_default();
        year.totals.add(a);
        year.months[m as usize - 1].add(a);
        if (m, d) <= (this_month, this_day) {
            year.to_date.add(a);
        }
        let n = year_day(*day);
        match year.points.last_mut() {
            Some(last) if last.0 == n => last.1 = year.totals,
            _ => {
                if year.points.is_empty() && n > 1 {
                    year.points.push((1, Totals::default()));
                }
                year.points.push((n, year.totals));
            }
        }
    }

    let months = years
        .iter()
        .flat_map(|(&year, y)| {
            let n = if year == this_year { this_month } else { 12 };
            (1..=n).map(move |m| MonthTotal {
                year,
                month: m as u8,
                totals: y.months[m as usize - 1],
            })
        })
        .collect();
    let rows = years
        .iter()
        .rev()
        .map(|(&year, y)| {
            let to_date = year == this_year;
            let previous = years
                .get(&(year - 1))
                .map(|p| if to_date { p.to_date } else { p.totals });
            YearRow {
                year,
                totals: y.totals,
                previous,
                to_date,
            }
        })
        .collect();
    let curves = years
        .into_iter()
        .rev()
        .map(|(year, y)| YearCurve {
            year,
            points: y.points,
        })
        .collect();
    Stats {
        filters,
        weeks,
        months,
        years: rows,
        curves,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::RideAnalysis;
    use crate::analytics::testutil::{act, d};

    fn ride(id: &str, day: &str, km: f64) -> Activity {
        let mut a = act(id, d(day), None, 3600);
        a.sport = Sport::Cycling;
        a.distance_m = Some(km * 1000.0);
        a
    }

    fn km(t: &Totals) -> f64 {
        t.distance_m / 1000.0
    }

    /// Cycling stats on 15 June 2026.
    fn mid_2026(acts: &[Activity]) -> Stats {
        stats(acts, SportFilter::Cycling, 0, d("2026-06-15"))
    }

    /// The (day of year, total km) points of the newest year's curve.
    fn curve_km(s: &Stats) -> Vec<(u16, f64)> {
        s.curves[0].points.iter().map(|(n, t)| (*n, km(t))).collect()
    }

    #[test]
    fn stats_weeks_zero_filled_and_cross_year() {
        let acts = [ride("a", "2025-12-30", 10.0), ride("b", "2026-01-02", 5.0)];
        let s = stats(&acts, SportFilter::Cycling, 0, d("2026-01-20"));
        let got: Vec<_> = s
            .weeks
            .iter()
            .map(|w| (w.start, w.totals.count, km(&w.totals)))
            .collect();
        assert_eq!(
            got,
            [
                (d("2025-12-29"), 2, 15.0),
                (d("2026-01-05"), 0, 0.0),
                (d("2026-01-12"), 0, 0.0),
                (d("2026-01-19"), 0, 0.0),
            ]
        );
        // Months and years split the same week by local day.
        assert_eq!(s.months.len(), 12 + 1);
        assert_eq!((s.months[11].year, s.months[11].month), (2025, 12));
        assert_eq!(km(&s.months[11].totals), 10.0);
        assert_eq!((s.months[12].year, s.months[12].month), (2026, 1));
        assert_eq!(km(&s.months[12].totals), 5.0);
    }

    #[test]
    fn stats_months_by_local_day() {
        let mut a = ride("a", "2026-01-31", 10.0);
        a.start_time = d("2026-01-31").start_ms(0) + 23 * 3_600_000 + 1_800_000;
        let s = stats(&[a], SportFilter::All, 60, d("2026-03-10"));
        let counts: Vec<_> = s.months.iter().map(|m| m.totals.count).collect();
        assert_eq!(counts, [0, 1, 0]); // January to March of the current year
    }

    #[test]
    fn stats_year_rows_to_date() {
        let acts = [
            ride("a", "2025-03-01", 10.0),
            ride("b", "2025-06-15", 1.0), // the same date counts
            ride("c", "2025-10-01", 20.0),
            ride("d", "2026-02-01", 30.0),
            ride("e", "2022-02-01", 7.0),
        ];
        let s = mid_2026(&acts);
        let rows: Vec<_> = s
            .years
            .iter()
            .map(|y| {
                (
                    y.year,
                    km(&y.totals),
                    y.previous.as_ref().map(km),
                    y.to_date,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (2026, 30.0, Some(11.0), true),
                (2025, 31.0, None, false),
                (2022, 7.0, None, false),
            ]
        );
    }

    #[test]
    fn stats_one_year_of_data() {
        let s = mid_2026(&[ride("a", "2026-03-01", 10.0)]);
        assert_eq!(s.years.len(), 1);
        assert_eq!(s.years[0].previous, None);
        assert_eq!(s.curves.len(), 1);
        assert_eq!(s.months.len(), 6);
    }

    #[test]
    fn stats_curves_cumulative() {
        let acts = [
            ride("a", "2026-01-05", 4.0),
            ride("a2", "2026-01-05", 6.0),
            ride("b", "2026-02-09", 20.0),
        ];
        let s = mid_2026(&acts);
        assert_eq!(curve_km(&s), [(1, 0.0), (5, 10.0), (40, 30.0)]);
        // New Year's Day itself, and a leap year's last day.
        let acts = [ride("a", "2024-01-01", 3.0), ride("b", "2024-12-31", 4.0)];
        let s = mid_2026(&acts);
        assert_eq!(curve_km(&s), [(1, 3.0), (366, 7.0)]);
    }

    #[test]
    fn stats_filters_only_with_data() {
        let mut run = ride("r", "2026-01-05", 8.0);
        run.sport = Sport::Running;
        let mut indoor = ride("i", "2026-01-06", 30.0);
        indoor.sport = Sport::IndoorCycling;
        let mut gone = ride("g", "2026-01-07", 30.0);
        gone.deleted = true;
        let acts = [run, indoor, gone, ride("future", "2026-07-01", 1.0)];
        use SportFilter as F;
        let s = stats(&acts, F::Running, 0, d("2026-06-15"));
        assert_eq!(s.filters, [F::Cycling, F::Indoor, F::Running, F::All]);
        assert_eq!(km(&s.years[0].totals), 8.0);
        assert_eq!(s.years[0].totals.count, 1);
        assert_eq!(
            stats(&acts, F::All, 0, d("2026-06-15")).years[0]
                .totals
                .count,
            2
        );
        let empty = mid_2026(&[]);
        assert!(empty.filters.is_empty() && empty.weeks.is_empty() && empty.months.is_empty());
        assert!(empty.years.is_empty() && empty.curves.is_empty());
    }

    #[test]
    fn stats_ascent_outdoors_only() {
        let climb = |mut a: Activity, sport| {
            a.sport = sport;
            a.analysis = Some(RideAnalysis {
                ascent_m: Some(300.0),
                ..Default::default()
            });
            a
        };
        let acts = [
            climb(ride("a", "2026-01-05", 1.0), Sport::GravelCycling),
            climb(ride("b", "2026-01-06", 1.0), Sport::IndoorCycling),
            ride("c", "2026-01-07", 1.0),
        ];
        let s = mid_2026(&acts);
        assert_eq!(s.years[0].totals.ascent_m, 300.0);
        assert_eq!(s.years[0].totals.moving_s, 3 * 3600);
    }

    #[test]
    fn stats_serde_shape() {
        let s = stats(
            &[ride("a", "2026-01-05", 4.0)],
            SportFilter::Outdoor,
            0,
            d("2026-01-06"),
        );
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(
            v["filters"],
            serde_json::json!(["cycling", "outdoor", "all"])
        );
        assert_eq!(v["weeks"][0]["start"], "2026-01-05");
        assert_eq!(v["weeks"][0]["totals"]["distanceM"], 4000.0);
        assert_eq!(v["years"][0]["toDate"], true);
        assert_eq!(v["curves"][0]["points"][1][0], 5);
        assert_eq!(v["curves"][0]["points"][1][1]["movingS"], 3600);
    }
}
