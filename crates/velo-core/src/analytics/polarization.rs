//! Training intensity distribution over Seiler's three zones and the
//! polarization index (Treff et al. 2019, "The Polarization-Index: A Simple
//! Calculation to Distinguish Polarized From Non-polarized Training Intensity
//! Distributions", Front. Physiol. 10:707).
//!
//! `PI = log10(Z1 / Z2 × Z3 × 100)` with zone fractions (0–1). Special cases per
//! Treff: Z2 = 0 → use 0.01 for Z2; Z3 = 0 → PI = 0; Z3 > Z1 → not computed
//! (`None`). Apex-Velo-Lab `velo-power.js` (`seiler`, MIT) returns null whenever
//! Z2 or Z3 is 0; we follow Treff instead.
//!
//! Per-ride Seiler seconds come from [`super::ride::RideAnalysis::seiler_s`]
//! (by power, else by HR, D-33).

use serde::{Deserialize, Serialize};

use super::day::Day;
use crate::activity::Activity;

/// PI above this is "polarized".
pub const PI_POLARIZED: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PolarModel {
    /// PI > 2.0
    Polarized,
    /// Z1 > Z2 > Z3
    Pyramidal,
    /// Z2 the largest share
    Threshold,
    Other,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Polarization {
    /// Seconds in Seiler zones 1–3.
    pub seconds: [u32; 3],
    /// Share of each zone in percent (0–100); zeros when there is no data.
    pub pct: [f64; 3],
    pub index: Option<f64>,
    pub model: PolarModel,
    /// Seconds (of `seconds`) that were binned by HR rather than power.
    pub hr_based_s: u32,
}

/// Polarization index from zone fractions (0–1), Treff 2019 rules. `None` when
/// there is no data or Z3 > Z1.
pub fn polarization_index(f: [f64; 3]) -> Option<f64> {
    if f.iter().sum::<f64>() <= 0.0 || f[2] > f[0] {
        return None;
    }
    if f[2] <= 0.0 {
        return Some(0.0);
    }
    let z2 = if f[1] <= 0.0 { 0.01 } else { f[1] };
    Some((f[0] / z2 * f[2] * 100.0).log10())
}

/// Classify a distribution (fractions) and its index.
pub fn model(f: [f64; 3], index: Option<f64>) -> PolarModel {
    if index.is_some_and(|pi| pi > PI_POLARIZED) {
        PolarModel::Polarized
    } else if f[0] > f[1] && f[1] > f[2] {
        PolarModel::Pyramidal
    } else if f[1] > 0.0 && f[1] > f[0] && f[1] >= f[2] {
        PolarModel::Threshold
    } else {
        PolarModel::Other
    }
}

/// Seiler distribution from per-seconds totals.
pub fn from_seconds(seconds: [u32; 3], hr_based_s: u32) -> Polarization {
    let total: u32 = seconds.iter().sum();
    let f = if total > 0 {
        seconds.map(|s| f64::from(s) / f64::from(total))
    } else {
        [0.0; 3]
    };
    let index = polarization_index(f);
    Polarization {
        seconds,
        pct: f.map(|x| x * 100.0),
        index,
        model: model(f, index),
        hr_based_s,
    }
}

/// Distribution of the non-deleted activities started on local days `from..=to`.
pub fn polarization(acts: &[Activity], tz_offset_min: i32, from: Day, to: Day) -> Polarization {
    let mut seconds = [0u32; 3];
    let mut hr_based_s = 0;
    for a in acts.iter().filter(|a| !a.deleted) {
        let day = Day::of_ms(a.start_time, tz_offset_min);
        if day < from || day > to {
            continue;
        }
        let Some(an) = &a.analysis else { continue };
        let Some(s) = an.seiler_s else { continue };
        for (acc, x) in seconds.iter_mut().zip(s) {
            *acc += x;
        }
        if an.hr_source {
            hr_based_s += s.iter().sum::<u32>();
        }
    }
    from_seconds(seconds, hr_based_s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::ride::RideAnalysis;
    use crate::analytics::testutil::{self, act, d};

    fn close(a: f64, b: f64) -> bool {
        testutil::close(a, b, 1e-9)
    }

    #[test]
    fn index_rules() {
        // Treff's example-like polarized split 80/5/15: log10(16 × 15) = 2.380…
        assert!(close(
            polarization_index([0.80, 0.05, 0.15]).unwrap(),
            (0.80f64 / 0.05 * 0.15 * 100.0).log10()
        ));
        // Z2 = 0 → 0.01.
        assert!(close(
            polarization_index([0.85, 0.0, 0.15]).unwrap(),
            (85.0f64 * 0.15 * 100.0).log10()
        ));
        // Z3 = 0 → 0.
        assert_eq!(polarization_index([0.7, 0.3, 0.0]), Some(0.0));
        // Z3 > Z1 → not computed.
        assert_eq!(polarization_index([0.3, 0.2, 0.5]), None);
        assert_eq!(polarization_index([0.0; 3]), None);
    }

    #[test]
    fn models() {
        for (seconds, model) in [
            ([80, 5, 15], PolarModel::Polarized),
            ([70, 20, 10], PolarModel::Pyramidal),
            ([30, 50, 20], PolarModel::Threshold),
            ([20, 20, 60], PolarModel::Other),
            ([100, 0, 0], PolarModel::Other),
        ] {
            assert_eq!(from_seconds(seconds, 0).model, model, "{seconds:?}");
        }
        let empty = from_seconds([0; 3], 0);
        assert_eq!(
            (empty.index, empty.model, empty.pct),
            (None, PolarModel::Other, [0.0; 3])
        );
        let p = from_seconds([75, 15, 10], 0);
        assert!(close(p.pct[0], 75.0) && close(p.pct.iter().sum::<f64>(), 100.0));
    }

    #[test]
    fn sums_activities_in_range() {
        let with = |id, day, s: [u32; 3], hr| {
            let mut a = act(id, d(day), None, 0);
            a.analysis = Some(RideAnalysis {
                seiler_s: Some(s),
                hr_source: hr,
                ..Default::default()
            });
            a
        };
        let mut gone = with("x", "2026-11-20", [999, 0, 0], false);
        gone.deleted = true;
        let acts = [
            with("a", "2026-11-20", [600, 100, 50], false),
            with("b", "2026-11-21", [300, 0, 50], true),
            with("c", "2026-11-01", [5000, 0, 0], false), // out of range
            act("no-analysis", d("2026-11-21"), Some(50.0), 3600),
            gone,
        ];
        let p = polarization(&acts, 0, d("2026-11-10"), d("2026-11-21"));
        assert_eq!(p.seconds, [900, 100, 100]);
        assert_eq!(p.hr_based_s, 350);
        // PI = log10(900/100 × 100/1100 × 100) = 1.91: not polarized, Z2 = Z3: not pyramidal.
        assert_eq!(p.model, PolarModel::Other);
        assert!(close(
            p.index.unwrap(),
            (9.0f64 * (100.0 / 1100.0) * 100.0).log10()
        ));
        let none = polarization(&[], 0, d("2026-11-10"), d("2026-11-21"));
        assert_eq!((none.seconds, none.index), ([0; 3], None));
    }
}
