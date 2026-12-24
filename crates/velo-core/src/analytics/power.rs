//! Power-duration curve across activities and the critical-power model.
//!
//! Ported from Apex-Velo-Lab `js/velo-power.js` (MIT): `envelope` (best of many
//! curves, remembering the ride of each point) and `fitCp2` (2-parameter
//! work-time fit: `work = CP × t + W′` by least squares over the 3–20 min bests).
//!
//! **Deviation from Apex:** Apex's `fitModel` additionally down-weights
//! submaximal bests (the "envelope" pass), fits Pmax and rejects implausible
//! models. The contract asks for the plain linear fit; we port `fitCp2` without
//! the envelope pass and only reject non-positive CP or W′.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::activity::Activity;

/// Shortest and longest durations used by the CP fit (s).
pub const CP_MIN_S: u32 = 180;
pub const CP_MAX_S: u32 = 1200;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurvePoint {
    pub duration_s: u32,
    pub watts: f64,
    /// Activity that set this best.
    pub activity_id: String,
    /// Its start (ms since the Unix epoch).
    pub start_time: i64,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpModel {
    pub cp_w: f64,
    /// Coefficient of determination of the work-time fit.
    pub r2: f64,
}

/// Best power per duration over the non-deleted rides (a watch also measures running power,
/// which is far higher and says nothing about the bike) started at or after
/// `since_ms` (all when `None`), from their stored `analysis.power_bests`.
/// Sorted by duration. On a tie the earlier ride keeps the point.
pub fn power_curve(acts: &[Activity], since_ms: Option<i64>) -> Vec<CurvePoint> {
    let mut best: BTreeMap<u32, CurvePoint> = BTreeMap::new();
    for a in acts
        .iter()
        .filter(|a| !a.deleted && a.sport.is_cycling() && since_ms.is_none_or(|s| a.start_time >= s))
    {
        let Some(an) = &a.analysis else { continue };
        for b in &an.power_bests {
            if !(b.watts.is_finite() && b.watts > 0.0) {
                continue;
            }
            let better = match best.get(&b.duration_s) {
                None => true,
                Some(cur) => {
                    b.watts > cur.watts
                        || (b.watts == cur.watts
                            && (a.start_time, a.id.as_str())
                                < (cur.start_time, cur.activity_id.as_str()))
                }
            };
            if better {
                best.insert(
                    b.duration_s,
                    CurvePoint {
                        duration_s: b.duration_s,
                        watts: b.watts,
                        activity_id: a.id.clone(),
                        start_time: a.start_time,
                    },
                );
            }
        }
    }
    best.into_values().collect()
}

/// CP and W′ from a linear regression of work (J = P × t) against time over the
/// curve points with 180 s ≤ t ≤ 1200 s: CP = slope, W′ = intercept. `None` with
/// fewer than 3 points, a degenerate fit, or a non-positive CP or W′.
pub fn critical_power(curve: &[CurvePoint]) -> Option<CpModel> {
    let pts: Vec<(f64, f64)> = curve
        .iter()
        .filter(|p| {
            (CP_MIN_S..=CP_MAX_S).contains(&p.duration_s) && p.watts.is_finite() && p.watts > 0.0
        })
        .map(|p| (f64::from(p.duration_s), p.watts * f64::from(p.duration_s)))
        .collect();
    if pts.len() < 3 {
        return None;
    }
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pts.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in &pts {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx <= 0.0 {
        return None;
    }
    let cp = sxy / sxx;
    let w = my - cp * mx;
    let r2 = if syy > 0.0 {
        sxy * sxy / (sxx * syy)
    } else {
        1.0
    };
    (cp > 0.0 && w > 0.0).then_some(CpModel {
        cp_w: cp,
        r2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::testutil::{act, bests, d};

    fn with_bests(id: &str, day: &str, points: &[(u32, f64)]) -> Activity {
        let mut a = act(id, d(day), None, 3600);
        a.analysis = Some(bests(points));
        a
    }

    fn point(duration_s: u32, watts: f64) -> CurvePoint {
        CurvePoint {
            duration_s,
            watts,
            activity_id: String::new(),
            start_time: 0,
        }
    }

    #[test]
    fn curve_envelope() {
        let a = with_bests("a", "2026-01-01", &[(5, 900.0), (60, 400.0), (300, 300.0)]);
        let b = with_bests("b", "2026-11-01", &[(5, 800.0), (60, 450.0)]);
        let c = with_bests("c", "2026-11-02", &[(60, 450.0)]); // tie: b is earlier
        let mut gone = with_bests("x", "2026-11-03", &[(5, 2000.0)]);
        gone.deleted = true;
        let mut run = with_bests("run", "2026-11-03", &[(60, 700.0), (1200, 460.0)]);
        run.sport = crate::activity::Sport::Running;
        let acts = [c, a, b, gone, run, act("none", d("2026-11-04"), Some(10.0), 60)];
        let curve = power_curve(&acts, None);
        let got: Vec<_> = curve
            .iter()
            .map(|p| (p.duration_s, p.watts, p.activity_id.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![(5, 900.0, "a"), (60, 450.0, "b"), (300, 300.0, "a")]
        );
        assert_eq!(curve[1].start_time, acts[2].start_time);
        // Since: only the November rides.
        let since = d("2026-10-01").start_ms(0);
        let got: Vec<_> = power_curve(&acts, Some(since))
            .iter()
            .map(|p| (p.duration_s, p.watts))
            .collect();
        assert_eq!(got, vec![(5, 800.0), (60, 450.0)]);
        assert!(power_curve(&[], None).is_empty());
    }

    #[test]
    fn cp_exact_fit() {
        // P(t) = CP + W′/t with CP 250, W′ 20 kJ: the fit is exact.
        let curve: Vec<_> = [60, 180, 300, 600, 1200, 3600]
            .iter()
            .map(|&t| point(t, 250.0 + 20_000.0 / f64::from(t)))
            .collect();
        let m = critical_power(&curve).unwrap();
        assert!((m.cp_w - 250.0).abs() < 1e-9);
        assert!((m.r2 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn cp_hand_regression() {
        // Points: (180, 400 W) (300, 340 W) (600, 290 W) → work 72k, 102k, 174k.
        // mean t = 360, mean work = 116k; sxy = (−180)(−44k)+(−60)(−14k)+(240)(58k) = 22.68M;
        // sxx = 32400+3600+57600 = 93600 → CP = 242.307…, W′ = 116000 − 242.307×360 = 28769.2…
        let m = critical_power(&[point(180, 400.0), point(300, 340.0), point(600, 290.0)]).unwrap();
        assert!((m.cp_w - 22_680_000.0 / 93_600.0).abs() < 1e-9);
        assert!(m.r2 > 0.99 && m.r2 <= 1.0);
    }

    #[test]
    fn cp_rejects() {
        for (why, curve) in [
            ("fewer than 3 points in 3–20 min", &[(60, 500.0), (180, 400.0), (1200, 300.0), (3600, 250.0)][..]),
            ("empty", &[]),
            ("flat: W′ = 0", &[(180, 300.0), (300, 300.0), (600, 300.0)]),
            ("rising (nonsense): W′ < 0", &[(180, 200.0), (300, 300.0), (600, 400.0)]),
        ] {
            let points: Vec<_> = curve.iter().map(|&(t, w)| point(t, w)).collect();
            assert_eq!(critical_power(&points), None, "{why}");
        }
    }
}
