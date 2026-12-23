//! Daily load series and form (D-33): CTL/ATL/TSB, Form %, monotony/strain and
//! rest days, computed on the fly from the activity list.
//!
//! CTL/ATL follow Apex-Velo-Lab `js/velo-analytics.js` (`calculatePmcHistory`,
//! MIT): exponentially weighted averages with `k = 1 − e^(−1/τ)`, τ = 42 d (CTL)
//! and 7 d (ATL), updated once per calendar day including rest days:
//! `ctl += (load − ctl) × k`. This is also intervals.icu's constant. (The older
//! TrainingPeaks form uses `k = 1/τ`; the two differ by ~1 % for τ = 42.)
//!
//! **Deviation from Apex:** Apex reports TSB = CTL − ATL of the same day; we follow
//! the contract (and TrainingPeaks / intervals.icu): TSB of a day is CTL − ATL of
//! the *previous* day, the form going into that day.
//!
//! Band thresholds are ideas from Dreeve / intervals.icu (no code taken).

use serde::{Deserialize, Serialize};

use super::day::Day;
use crate::activity::Activity;

pub const CTL_DAYS: f64 = 42.0;
pub const ATL_DAYS: f64 = 7.0;

/// A rest day: load under this…
pub const REST_MAX_LOAD: f64 = 20.0;
/// …and moving time under this (s).
pub const REST_MAX_MOVING_S: u32 = 1800;
/// Monotony above this is "high" (Foster).
pub const MONOTONY_HIGH: f64 = 2.0;

/// Smoothing constant for a time constant `tau_days`: `1 − e^(−1/τ)`.
pub fn smoothing(tau_days: f64) -> f64 {
    1.0 - (-1.0 / tau_days).exp()
}

/// One local calendar day of training.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayLoad {
    pub date: Day,
    /// Sum of the activities' [`Activity::load`]; activities without one count 0.
    pub load: f64,
    pub moving_s: u32,
    pub distance_m: f64,
    pub activities: u32,
    /// Activities of the day without any load (no TSS, no hrTSS).
    pub missing_load: u32,
}

impl DayLoad {
    /// Load < 20 and moving time < 30 min.
    pub fn is_rest(&self) -> bool {
        self.load < REST_MAX_LOAD && self.moving_s < REST_MAX_MOVING_S
    }
}

/// One entry per day in `from..=to` (zeros included), from the non-deleted
/// activities. An activity belongs to the local day of its start
/// (`tz_offset_min` minutes east of UTC, see [`Day::of_ms`]). Empty when `to < from`.
pub fn daily_loads(acts: &[Activity], tz_offset_min: i32, from: Day, to: Day) -> Vec<DayLoad> {
    if to < from {
        return Vec::new();
    }
    let mut days: Vec<DayLoad> = (from.0..=to.0)
        .map(|d| DayLoad {
            date: Day(d),
            ..Default::default()
        })
        .collect();
    for a in acts.iter().filter(|a| !a.deleted) {
        let day = Day::of_ms(a.start_time, tz_offset_min);
        if day < from || day > to {
            continue;
        }
        let e = &mut days[day.since(from) as usize];
        match a.load() {
            Some(l) => e.load += l,
            None => e.missing_load += 1,
        }
        e.moving_s += a.moving_s;
        e.distance_m += a
            .distance_m
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(0.0);
        e.activities += 1;
    }
    days
}

/// Fitness of one day. `tsb` is the form going into the day (yesterday's
/// CTL − ATL); `ctl` and `atl` include the day's load.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fitness {
    pub date: Day,
    pub load: f64,
    pub ctl: f64,
    pub atl: f64,
    pub tsb: f64,
}

/// CTL/ATL/TSB for each day of `days` (in date order), starting from
/// `ctl0`/`atl0` the day before the first entry. Missing dates between entries
/// count as zero-load days, so the decay stays right if the series has holes.
pub fn fitness_series(days: &[DayLoad], ctl0: f64, atl0: f64) -> Vec<Fitness> {
    let (kc, ka) = (smoothing(CTL_DAYS), smoothing(ATL_DAYS));
    let (mut ctl, mut atl) = (ctl0, atl0);
    let mut prev: Option<Day> = None;
    let mut out = Vec::with_capacity(days.len());
    for d in days {
        if let Some(p) = prev {
            for _ in 1..d.date.since(p).max(1) {
                ctl -= ctl * kc;
                atl -= atl * ka;
            }
        }
        prev = Some(d.date);
        let tsb = ctl - atl;
        ctl += (d.load - ctl) * kc;
        atl += (d.load - atl) * ka;
        out.push(Fitness {
            date: d.date,
            load: d.load,
            ctl,
            atl,
            tsb,
        });
    }
    out
}

/// Form % = TSB as a share of fitness; CTL is floored at 20 so a new rider's tiny CTL
/// doesn't blow the ratio up.
pub fn form_pct(tsb: f64, ctl: f64) -> f64 {
    tsb / ctl.max(20.0) * 100.0
}

/// Form band from Form % (see [`form_pct`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FormBand {
    /// > +20 %: rested for a long time, fitness fading.
    Transition,
    /// +5 … +20 %: ready to race or test.
    Fresh,
    /// −10 … +5 % (−10 excluded, +5 excluded).
    Neutral,
    /// −35 … −10 % (−35 and −10 included): productive training.
    Optimal,
    /// < −35 %.
    Overreaching,
}

impl FormBand {
    pub fn of(form_pct: f64) -> FormBand {
        if form_pct > 20.0 {
            FormBand::Transition
        } else if form_pct >= 5.0 {
            FormBand::Fresh
        } else if form_pct > -10.0 {
            FormBand::Neutral
        } else if form_pct >= -35.0 {
            FormBand::Optimal
        } else {
            FormBand::Overreaching
        }
    }
}

fn last_n(days: &[DayLoad], n: usize) -> &[DayLoad] {
    &days[days.len().saturating_sub(n)..]
}

/// Foster's monotony over the last 7 entries: mean ÷ population standard
/// deviation of the daily load (days missing from a short slice count as zero).
/// `None` when the deviation is 0 (including a week without load).
pub fn monotony(days: &[DayLoad]) -> Option<f64> {
    let mut loads: Vec<f64> = last_n(days, 7).iter().map(|d| d.load).collect();
    loads.resize(7, 0.0);
    let mean = loads.iter().sum::<f64>() / 7.0;
    let var = loads.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / 7.0;
    let sd = var.sqrt();
    (sd > 1e-9).then(|| mean / sd)
}

/// Foster's strain: weekly load (last 7 entries) × monotony.
pub fn strain(days: &[DayLoad]) -> Option<f64> {
    monotony(days).map(|m| m * last_n(days, 7).iter().map(|d| d.load).sum::<f64>())
}

/// Rest-day counts. A rest day: load < 20 and moving time < 30 min.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestDays {
    /// Rest days among the last 7 days, today included.
    pub last7: u32,
    /// Rest days among the last 28 days, today included.
    pub last28: u32,
    /// Days since the latest rest day in the series (0 = today, which counts as
    /// rest until something is ridden). `None` when there is none.
    pub days_since_last: Option<u32>,
}

/// Rest days of a series ending today. Days missing from a short slice are not
/// counted.
pub fn rest_days(days: &[DayLoad]) -> RestDays {
    let count = |n| last_n(days, n).iter().filter(|d| d.is_rest()).count() as u32;
    RestDays {
        last7: count(7),
        last28: count(28),
        days_since_last: days
            .iter()
            .rev()
            .position(DayLoad::is_rest)
            .map(|i| i as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::ride::RideAnalysis;
    use crate::analytics::testutil::{act, close, d, load_days as series};

    #[test]
    fn constant_load_hand_value() {
        // 100 TSS/day for 42 days: CTL = 100 × (1 − (1 − k)^42) = 100 × (1 − e^−1) = 63.212…
        let f = fitness_series(&series(&[100.0; 42]), 0.0, 0.0);
        assert!(close(f[41].ctl, 100.0 * (1.0 - (-1.0f64).exp()), 1e-9));
        assert!(close(f[41].ctl, 63.212, 1e-3));
        // (The TrainingPeaks k = 1/42 would give 100 × (1 − (41/42)^42) = 63.654.)
        // ATL after 7 days: 63.2 too; after 42 days: 100 × (1 − e^−6) = 99.75.
        assert!(close(f[6].atl, 63.212, 1e-3));
        assert!(close(f[41].atl, 99.752, 1e-3));
        // First day: CTL = 100 × (1 − e^(−1/42)) = 2.35283…, TSB going in = 0.
        assert!(close(f[0].ctl, 2.35283, 1e-5));
        assert_eq!(f[0].tsb, 0.0);
        // TSB is yesterday's CTL − ATL.
        assert!(close(f[10].tsb, f[9].ctl - f[9].atl, 1e-12));
        assert!(f[41].tsb < -30.0);
    }

    #[test]
    fn decay_and_holes() {
        let f = fitness_series(&series(&[100.0, 0.0, 0.0, 0.0]), 0.0, 0.0);
        let kc = smoothing(42.0);
        assert!(close(f[3].ctl, 100.0 * kc * (1.0 - kc).powi(3), 1e-12));
        // Same thing with the zero days missing from the slice.
        let holey = [f[0], f[3]].map(|x| DayLoad {
            date: x.date,
            load: x.load,
            ..Default::default()
        });
        let g = fitness_series(&holey, 0.0, 0.0);
        assert!(close(g[1].ctl, f[3].ctl, 1e-12) && close(g[1].atl, f[3].atl, 1e-12));
        assert!(close(g[1].tsb, f[3].tsb, 1e-12));
        // Seeds.
        let h = fitness_series(&series(&[0.0]), 50.0, 70.0);
        assert!(close(h[0].tsb, -20.0, 1e-12));
        assert!(close(h[0].ctl, 50.0 * (1.0 - kc), 1e-12));
        assert!(fitness_series(&[], 1.0, 1.0).is_empty());
    }

    #[test]
    fn daily_loads_buckets() {
        let mut a1 = act("a1", d("2026-11-20"), Some(80.0), 3600);
        a1.distance_m = Some(30_000.0);
        let a2 = act("a2", d("2026-11-20"), None, 600); // no load
        let mut a3 = act("a3", d("2026-11-18"), Some(50.0), 1800);
        a3.deleted = true; // tombstone: ignored
        let mut a4 = act("a4", d("2026-11-19"), None, 1200);
        a4.analysis = Some(RideAnalysis {
            hr_tss: Some(30.0),
            ..Default::default()
        });
        let out_of_range = act("a5", d("2026-11-25"), Some(10.0), 600);
        let acts = [a1, a2, a3, a4, out_of_range];
        let days = daily_loads(&acts, 0, d("2026-11-17"), d("2026-11-21"));
        assert_eq!(days.len(), 5);
        assert_eq!(days[0].date, d("2026-11-17"));
        assert_eq!(
            days[1],
            DayLoad {
                date: d("2026-11-18"),
                ..Default::default()
            }
        );
        assert_eq!(days[2].load, 30.0);
        assert_eq!(
            days[3],
            DayLoad {
                date: d("2026-11-20"),
                load: 80.0,
                moving_s: 4200,
                distance_m: 30_000.0,
                activities: 2,
                missing_load: 1
            }
        );
        assert_eq!(days[4].activities, 0);
        assert!(daily_loads(&acts, 0, d("2026-11-21"), d("2026-11-20")).is_empty());
        assert_eq!(
            daily_loads(&[], 0, d("2026-11-21"), d("2026-11-21")).len(),
            1
        );
    }

    #[test]
    fn tz_offset_crosses_midnight() {
        // Starts 23:30 UTC on the 20th: the 21st in Paris (+60), the 20th in UTC and New York.
        let mut a = act("a", d("2026-11-20"), Some(50.0), 3600);
        a.start_time = d("2026-11-20").start_ms(0) + 23 * 3_600_000 + 1_800_000;
        let acts = [a];
        let at = |tz| {
            daily_loads(&acts, tz, d("2026-11-20"), d("2026-11-21"))
                .iter()
                .map(|x| x.activities)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(0), vec![1, 0]);
        assert_eq!(at(60), vec![0, 1]);
        assert_eq!(at(-300), vec![1, 0]);
    }

    #[test]
    fn form_pct_floors_ctl() {
        assert!(close(form_pct(-20.0, 80.0), -25.0, 1e-12));
        assert!(close(form_pct(-10.0, 5.0), -50.0, 1e-12));
    }

    #[test]
    fn bands() {
        use FormBand as F;
        let cases = [
            (30.0, F::Transition),
            (20.1, F::Transition),
            (20.0, F::Fresh),
            (5.0, F::Fresh),
            (4.9, F::Neutral),
            (-9.9, F::Neutral),
            (-10.0, F::Optimal),
            (-35.0, F::Optimal),
            (-36.0, F::Overreaching),
        ];
        for (t, b) in cases {
            assert_eq!(FormBand::of(t), b, "{t}");
        }
    }

    #[test]
    fn monotony_and_strain() {
        // 100,0,100,0,100,0,100: mean 400/7, sd = sqrt(mean × (100 − mean)) (two values).
        let s = series(&[100.0, 0.0, 100.0, 0.0, 100.0, 0.0, 100.0]);
        let mean: f64 = 400.0 / 7.0;
        let sd = (mean * (100.0 - mean)).sqrt();
        assert!(close(monotony(&s).unwrap(), mean / sd, 1e-12));
        assert!(close(strain(&s).unwrap(), 400.0 * mean / sd, 1e-9));
        assert_eq!(monotony(&series(&[60.0; 7])), None);
        assert_eq!(monotony(&series(&[0.0; 7])), None);
        assert_eq!(strain(&series(&[0.0; 7])), None);
        // Only the last 7 days count.
        let mut long = vec![0.0; 3];
        long.extend([60.0; 7]);
        assert_eq!(monotony(&series(&long)), None);
    }

    #[test]
    fn rest_day_counts() {
        let mut s = series(&[0.0; 30]);
        for (i, x) in s.iter_mut().enumerate() {
            if i % 2 == 0 {
                x.load = 50.0;
            }
        }
        s[29].load = 10.0;
        s[29].moving_s = 1800; // 30 min: not rest
        let r = rest_days(&s);
        assert_eq!(r.last7, 3);
        assert_eq!(r.last28, 13); // odd indices 3..=27
        assert_eq!(r.days_since_last, Some(2)); // index 27 is odd → rest; 28 ridden; 29 not rest
        let r = rest_days(&series(&[50.0; 10]));
        assert_eq!(
            r,
            RestDays {
                last7: 0,
                last28: 0,
                days_since_last: None
            }
        );
        assert_eq!(rest_days(&series(&[19.9])).days_since_last, Some(0));
        assert_eq!(rest_days(&[]), RestDays::default());
    }
}
