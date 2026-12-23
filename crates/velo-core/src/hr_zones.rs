//! Heart-rate zones (D-51): five zones whose upper bounds (Z1–Z4; Z5 is everything
//! above) are fractions of a base chosen by the method. Default method: percent of
//! heart-rate reserve (Karvonen, %HRR / %RFC).
//!
//! Like [`crate::zones`], upper bounds are inclusive, and bpm bounds are rounded to whole
//! bpm so the bins and the table the rider reads agree. The frontend mirrors the
//! arithmetic in `src/lib/hrZones.ts` (checked against the same numbers).

use crate::analytics::HrProfile;
use serde::{Deserialize, Serialize};

pub const HR_ZONE_COUNT: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HrZoneMethod {
    /// `rest + f·(max − rest)`.
    #[default]
    Hrr,
    /// `f·max`.
    MaxHr,
    /// `f·LTHR`.
    Lthr,
}

impl HrZoneMethod {
    /// Default upper bounds of Z1–Z4. HRR and max HR: 60 / 70 / 80 / 90 %; LTHR (Friel-style): 81 / 89 / 93 / 99 %.
    pub fn default_limits(self) -> [f64; 4] {
        match self {
            HrZoneMethod::Hrr | HrZoneMethod::MaxHr => [0.60, 0.70, 0.80, 0.90],
            HrZoneMethod::Lthr => [0.81, 0.89, 0.93, 0.99],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HrZones {
    pub method: HrZoneMethod,
    /// Upper bounds of Z1–Z4 as fractions of the method's base.
    pub limits: [f64; 4],
}

impl Default for HrZones {
    fn default() -> Self {
        HrZones::defaults(HrZoneMethod::Hrr)
    }
}

impl HrZones {
    pub fn defaults(method: HrZoneMethod) -> Self {
        HrZones { method, limits: method.default_limits() }
    }

    /// Limits strictly increasing and inside 0.2–1.25 (inclusive). Invalid limits are rejected, never clamped.
    pub fn validate(&self) -> Result<(), String> {
        if self.limits.iter().any(|l| !l.is_finite() || *l < 0.2 || *l > 1.25) {
            return Err("zone limits must be between 20 % and 125 %".into());
        }
        if self.limits.windows(2).any(|w| w[1] <= w[0]) {
            return Err("zone limits must increase from Z1 to Z4".into());
        }
        Ok(())
    }

    /// The bpm of fraction `f` of the method's base.
    pub fn bpm_at(&self, f: f64, p: &HrProfile) -> f64 {
        match self.method {
            HrZoneMethod::Hrr => p.resting_bpm + f * (p.max_bpm - p.resting_bpm),
            HrZoneMethod::MaxHr => f * p.max_bpm,
            HrZoneMethod::Lthr => f * p.lthr_bpm,
        }
    }

    /// Upper bounds of Z1–Z4 in whole bpm.
    pub fn bpm_bounds(&self, p: &HrProfile) -> [u16; 4] {
        self.limits.map(|f| self.bpm_at(f, p).round().max(0.0) as u16)
    }

    /// Zone (0-based, `0..5`) of a heart rate: the first whose bound holds it, else Z5.
    pub fn zone_index(&self, bpm: f64, p: &HrProfile) -> usize {
        let b = self.bpm_bounds(p);
        b.iter().position(|&u| bpm <= f64::from(u) + 1e-9).unwrap_or(4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> HrProfile {
        HrProfile { max_bpm: 213.0, resting_bpm: 46.0, lthr_bpm: 190.0, ..Default::default() }
    }

    #[test]
    fn each_method_gives_its_bounds() {
        let p = profile();
        assert_eq!(HrZones::default().bpm_bounds(&p), [146, 163, 180, 196], "HRR: 163 = 46 + 0.70 · 167");
        assert_eq!(HrZones::defaults(HrZoneMethod::MaxHr).bpm_bounds(&p), [128, 149, 170, 192]);
        assert_eq!(HrZones::defaults(HrZoneMethod::Lthr).bpm_bounds(&p), [154, 169, 177, 188]);
    }

    #[test]
    fn zone_index_is_inclusive_on_the_bound() {
        let (z, p) = (HrZones::default(), profile());
        for (bpm, zone) in [(100.0, 0), (146.0, 0), (147.0, 1), (163.0, 1), (164.0, 2), (196.0, 3), (197.0, 4), (250.0, 4)] {
            assert_eq!(z.zone_index(bpm, &p), zone, "{bpm}");
        }
    }

    #[test]
    fn invalid_limits_are_rejected() {
        for (limits, valid, why) in [
            (HrZones::default().limits, true, "the defaults"),
            ([0.2, 0.7, 0.8, 1.25], true, "20 % and 125 % are inside"),
            ([0.6, 0.6, 0.8, 0.9], false, "not strictly increasing"),
            ([0.7, 0.6, 0.8, 0.9], false, "decreasing"),
            ([0.1, 0.6, 0.8, 0.9], false, "too low"),
            ([0.6, 0.7, 0.8, 1.3], false, "too high"),
            ([0.6, 0.7, 0.8, f64::NAN], false, "not a number"),
        ] {
            assert_eq!(HrZones { limits, ..HrZones::default() }.validate().is_ok(), valid, "{why}");
        }
        assert!(HrZones::defaults(HrZoneMethod::Lthr).validate().is_ok());
    }

    #[test]
    fn serde_shape() {
        let v = serde_json::to_value(HrZones::default()).unwrap();
        assert_eq!(v["method"], "hrr");
        assert_eq!(serde_json::from_value::<HrZones>(serde_json::json!({"method":"maxHr","limits":[0.6,0.7,0.8,0.9]})).unwrap().method, HrZoneMethod::MaxHr);
    }
}
