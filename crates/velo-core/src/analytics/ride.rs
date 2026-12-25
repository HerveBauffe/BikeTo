//! Per-ride analysis, computed once from the 1 Hz samples and stored on the
//! activity (D-33): hrTSS, mean-max power bests, time in power zones (D-29) and
//! Seiler 3-zone time.
//!
//! Each [`Sample`] is one second (as in [`crate::activity`]); missing power counts
//! as 0 W in the power series (like NP), and is skipped in time-in-zones.
//!
//! Mean-max follows Apex-Velo-Lab `js/velo-power.js` (`mmp`;
//! MIT). hrTSS is Banister's TRIMP (Banister 1991, male weighting 0.64·e^(1.92·x))
//! normalised so one hour at LTHR = 100, the convention of TrainingPeaks' hrTSS.

use serde::{Deserialize, Serialize};

use super::aerobic::steady_ratio;
use super::efforts::{self, Reps};
use super::power::bests_after;
use crate::hr_zones::{HR_ZONE_COUNT, HrZones};
use crate::ride::Sample;
use crate::zones::{ZONE_COUNT, zone_index};

/// Bump when [`analyze`] changes, so stored analyses are recomputed (backfill).
pub const ANALYSIS_VERSION: u32 = 6;

/// Mean-max durations stored per ride (s).
pub const BEST_DURATIONS_S: &[u32] = &[
    1, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240, 300, 420, 600, 900, 1200, 1800, 2700, 3600,
    5400, 7200, 10800,
];

/// Seconds of HR needed for an hrTSS.
pub const MIN_HR_S: u32 = 60;
/// Resting HR used when the rider has not set one (D-33).
pub const DEFAULT_RESTING_HR: f64 = 60.0;

/// Heart-rate anchors of the rider (bpm).
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HrProfile {
    pub max_bpm: f64,
    pub resting_bpm: f64,
    pub lthr_bpm: f64,
    /// HR zone model (D-51); the default %HRR unless the rider changed it.
    #[serde(default)]
    pub zones: HrZones,
}

impl HrProfile {
    /// Fill the gaps per D-33: max HR, else 208 − 0.7 × age (Tanaka) from the birth
    /// year; resting HR, else 60; LTHR, else 0.9 × max HR. `None` without max HR
    /// and birth year, or when the values are inconsistent (max or LTHR not above
    /// resting HR, age ≤ 0).
    pub fn resolve(
        max: Option<u16>,
        resting: Option<u16>,
        lthr: Option<u16>,
        birth_year: Option<u16>,
        year_now: i32,
    ) -> Option<HrProfile> {
        let max_bpm = match (max.filter(|m| *m > 0), birth_year) {
            (Some(m), _) => f64::from(m),
            (None, Some(by)) => {
                let age = year_now - i32::from(by);
                if age <= 0 {
                    return None;
                }
                208.0 - 0.7 * f64::from(age)
            }
            (None, None) => return None,
        };
        let resting_bpm = resting
            .filter(|r| *r > 0)
            .map_or(DEFAULT_RESTING_HR, f64::from);
        let lthr_bpm = lthr.filter(|l| *l > 0).map_or(0.9 * max_bpm, f64::from);
        (max_bpm > resting_bpm && lthr_bpm > resting_bpm).then_some(HrProfile {
            max_bpm,
            resting_bpm,
            lthr_bpm,
            zones: HrZones::default(),
        })
    }

    /// Heart-rate reserve fraction, clamped to 0–1.
    fn hrr(&self, bpm: f64) -> f64 {
        ((bpm - self.resting_bpm) / (self.max_bpm - self.resting_bpm)).clamp(0.0, 1.0)
    }
}

pub struct AnalysisInput<'a> {
    pub samples: &'a [Sample],
    /// FTP at ride time; `None` or ≤ 0 leaves power zones empty.
    pub ftp_w: Option<f64>,
    pub hr: Option<HrProfile>,
}

/// Stored on [`crate::activity::Activity::analysis`]. JSON is camelCase.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RideAnalysis {
    pub version: u32,
    /// The same version, in a field that apps before version 6 don't know: they drop it with the
    /// other new fields when they save the ride, and a sync brings that back. Then it is 0, and
    /// the analysis is made again.
    #[serde(default)]
    pub fields: u32,
    pub hr_tss: Option<f64>,
    /// Mean-max power at each [`BEST_DURATIONS_S`] not longer than the ride;
    /// empty without power.
    #[serde(default)]
    pub power_bests: Vec<Best>,
    /// Seconds in power zones Z1–Z6 (D-29) at `ftp_w`; `None` without power or FTP.
    pub zone_s: Option<[u32; ZONE_COUNT]>,
    /// Seconds in the HR zones Z1–Z5 (D-51); `None` without HR data or an HR profile.
    #[serde(default)]
    pub hr_zone_s: Option<[u32; HR_ZONE_COUNT]>,
    /// Seconds in Seiler zones 1–3: by power when possible, else by HR (Z1+Z2, Z3, Z4+Z5).
    pub seiler_s: Option<[u32; 3]>,
    /// `seiler_s` came from HR.
    #[serde(default)]
    pub hr_source: bool,
    /// Metres climbed, from the FIT file (D-58); `None` without altitude.
    #[serde(default)]
    pub ascent_m: Option<f64>,
    /// The ride's repeated efforts, found in its power; `None` when nothing stands out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reps: Option<Reps>,
    /// Watts per heartbeat in the steady parts ([`steady_ratio`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aerobic: Option<f64>,
    /// Mean-max power once 1,000 and 1,500 kJ are done; empty when the ride is shorter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bests_after_1000: Vec<Best>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bests_after_1500: Vec<Best>,
    /// The rider's values when the file was recorded.
    #[serde(default)]
    pub rider: RiderThen,
}

/// The rider's values a FIT file carries: those the watch or head unit used that day.
/// Garmin's default maximum heart rate (185) is not one of them.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RiderThen {
    pub ftp_w: Option<f64>,
    pub max_hr: Option<u16>,
    pub lthr_bpm: Option<u16>,
    pub weight_kg: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Best {
    pub duration_s: u32,
    pub watts: f64,
}

fn valid_power(s: &Sample) -> Option<f64> {
    s.power_w.filter(|p| p.is_finite()).map(|p| p.max(0.0))
}

fn valid_hr(s: &Sample) -> Option<f64> {
    s.hr_bpm.filter(|h| *h > 0).map(f64::from)
}

/// Analyse a ride.
pub fn analyze(input: &AnalysisInput) -> RideAnalysis {
    let samples = input.samples;
    let has_power = samples.iter().any(|s| valid_power(s).is_some());
    let ftp = input.ftp_w.filter(|f| f.is_finite() && *f > 0.0);

    let power: Vec<f64> = if has_power {
        samples.iter().map(|s| valid_power(s).unwrap_or(0.0)).collect()
    } else {
        Vec::new()
    };
    let power_bests = if has_power {
        BEST_DURATIONS_S
            .iter()
            .filter_map(|&d| {
                mean_max(&power, d).map(|watts| Best {
                    duration_s: d,
                    watts,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    let zone_s = match (has_power, ftp) {
        (true, Some(ftp)) => {
            let mut z = [0u32; ZONE_COUNT];
            for p in samples.iter().filter_map(valid_power) {
                z[zone_index(p / ftp)] += 1;
            }
            Some(z)
        }
        _ => None,
    };

    let hr_zone_s = input.hr.and_then(|hr| {
        let mut z = [0u32; HR_ZONE_COUNT];
        for h in samples.iter().filter_map(valid_hr) {
            z[hr.zones.zone_index(h, &hr)] += 1;
        }
        (z.iter().sum::<u32>() > 0).then_some(z)
    });

    let (seiler_s, hr_source) = if let Some(z) = zone_s {
        (Some([z[0] + z[1], z[2] + z[3], z[4] + z[5]]), false)
    } else if let Some(z) = hr_zone_s {
        (Some([z[0] + z[1], z[2], z[3] + z[4]]), true)
    } else {
        (None, false)
    };

    RideAnalysis {
        version: ANALYSIS_VERSION,
        fields: ANALYSIS_VERSION,
        hr_tss: input.hr.and_then(|hr| hr_tss(samples, &hr)),
        power_bests,
        zone_s,
        hr_zone_s,
        seiler_s,
        hr_source,
        reps: ftp.and_then(|f| {
            let hr: Vec<Option<f64>> = samples.iter().map(valid_hr).collect();
            // a couple of long efforts in an outdoor ride are no set
            efforts::find(&power, &hr, &[], f, false).filter(|e| e.is_set())?.reps(f)
        }),
        aerobic: input.hr.and_then(|hr| steady_ratio(&power, samples, &hr)),
        bests_after_1000: bests_after(&power, 1000.0),
        bests_after_1500: bests_after(&power, 1500.0),
        ascent_m: None, // not in the samples, see `Activity::set_file_values`
        rider: RiderThen::default(),
    }
}

/// A ride drawn small: its power, or its heart rate without power, in a few equal steps.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideProfile {
    /// The steps are heart rate: `level` is then the share of the reserve, `zone` an HR zone.
    pub from_hr: bool,
    /// `None` where nothing was recorded.
    pub steps: Vec<Option<ProfileStep>>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStep {
    /// Mean power as a fraction of FTP, or heart rate as a fraction (0–1) of the reserve.
    pub level: f64,
    /// Zone index, 0 = Z1.
    pub zone: usize,
}

/// `None` without power and FTP, nor heart rate and its profile, or when shorter than `steps` seconds.
pub fn ride_profile(input: &AnalysisInput, steps: usize) -> Option<RideProfile> {
    let samples = input.samples;
    if steps == 0 || samples.len() < steps {
        return None;
    }
    let build = |from_hr: bool, value: &dyn Fn(&Sample) -> Option<f64>, step: &dyn Fn(f64) -> ProfileStep| RideProfile {
        from_hr,
        steps: (0..steps)
            .map(|i| {
                let part = &samples[i * samples.len() / steps..(i + 1) * samples.len() / steps];
                let (n, sum) = part.iter().filter_map(value).fold((0u32, 0.0), |(n, s), v| (n + 1, s + v));
                (n > 0).then(|| step(sum / f64::from(n)))
            })
            .collect(),
    };
    let ftp = input.ftp_w.filter(|f| f.is_finite() && *f > 0.0);
    if let Some(ftp) = ftp.filter(|_| samples.iter().any(|s| valid_power(s).is_some())) {
        return Some(build(false, &valid_power, &|w| ProfileStep { level: w / ftp, zone: zone_index(w / ftp) }));
    }
    let hr = input.hr.filter(|_| samples.iter().any(|s| valid_hr(s).is_some()))?;
    Some(build(true, &valid_hr, &|b| ProfileStep { level: hr.hrr(b), zone: hr.zones.zone_index(b, &hr) }))
}

/// Banister TRIMP rate per second at a heart-rate reserve fraction.
fn trimp_per_s(hrr: f64) -> f64 {
    hrr * 0.64 * (1.92 * hrr).exp() / 60.0
}

/// hrTSS: Banister TRIMP (per second `(1/60)·HRr·0.64·e^(1.92·HRr)`, HRr =
/// (hr − rest)/(max − rest) clamped 0–1) divided by the TRIMP of 3600 s at LTHR,
/// × 100. Samples without HR (or 0 bpm) are skipped. `None` under 60 s of HR or
/// when LTHR is at or below resting HR.
pub fn hr_tss(samples: &[Sample], hr: &HrProfile) -> Option<f64> {
    if hr.max_bpm <= hr.resting_bpm {
        return None;
    }
    let ref_hour = 3600.0 * trimp_per_s(hr.hrr(hr.lthr_bpm));
    if ref_hour <= 0.0 {
        return None;
    }
    let mut n = 0u32;
    let mut trimp = 0.0;
    for h in samples.iter().filter_map(valid_hr) {
        n += 1;
        trimp += trimp_per_s(hr.hrr(h));
    }
    (n >= MIN_HR_S).then(|| trimp / ref_hour * 100.0)
}

/// Best average power over `duration_s` consecutive seconds (1 Hz series).
/// `None` when the series is shorter than the duration or the duration is 0.
pub fn mean_max(power: &[f64], duration_s: u32) -> Option<f64> {
    let d = duration_s as usize;
    if d == 0 || d > power.len() {
        return None;
    }
    let mut sum: f64 = power[..d].iter().sum();
    let mut best = sum;
    for i in d..power.len() {
        sum += power[i] - power[i - d];
        best = best.max(sum);
    }
    Some(best / d as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::testutil::{close, sample};

    /// `n` seconds at the same power and heart rate.
    fn hold(n: usize, power: Option<f64>, hr: Option<u8>) -> Vec<Sample> {
        vec![sample(power, hr); n]
    }

    fn run(samples: &[Sample], ftp_w: Option<f64>, hr: Option<HrProfile>) -> RideAnalysis {
        analyze(&AnalysisInput { samples, ftp_w, hr })
    }

    const HR: HrProfile = HrProfile {
        max_bpm: 190.0,
        resting_bpm: 50.0,
        lthr_bpm: 170.0,
        zones: HrZones {
            method: crate::hr_zones::HrZoneMethod::Hrr,
            limits: [0.6, 0.7, 0.8, 0.9],
        },
    };

    /// The same rider with %LTHR zones: bounds 145 / 162 / 170 / 179.
    const HR_LTHR: HrProfile = HrProfile {
        zones: HrZones {
            method: crate::hr_zones::HrZoneMethod::Lthr,
            limits: [0.85, 0.95, 1.0, 1.05],
        },
        ..HR
    };

    #[test]
    fn resolve_hr_profile() {
        assert_eq!(HrProfile::resolve(None, None, None, None, 2026), None);
        let p = HrProfile::resolve(Some(190), Some(50), Some(170), None, 2026).unwrap();
        assert_eq!(p, HR);
        // From birth year: 208 − 0.7 × 46 = 175.8; resting 60; LTHR 0.9 × max.
        let p = HrProfile::resolve(None, None, None, Some(1980), 2026).unwrap();
        assert!(close(p.max_bpm, 175.8, 1e-9));
        assert_eq!(p.resting_bpm, 60.0);
        assert!(close(p.lthr_bpm, 0.9 * 175.8, 1e-9));
        // Max HR wins over the birth year.
        assert_eq!(
            HrProfile::resolve(Some(180), None, None, Some(1980), 2026)
                .unwrap()
                .max_bpm,
            180.0
        );
        // Inconsistent.
        assert_eq!(
            HrProfile::resolve(Some(55), Some(60), None, None, 2026),
            None
        );
        assert_eq!(
            HrProfile::resolve(Some(180), Some(60), Some(50), None, 2026),
            None
        );
        assert_eq!(HrProfile::resolve(None, None, None, Some(2030), 2026), None);
        // Zeros are "not set".
        assert_eq!(
            HrProfile::resolve(Some(0), Some(0), Some(0), Some(1980), 2026)
                .unwrap()
                .resting_bpm,
            60.0
        );
    }

    #[test]
    fn hr_tss_hour_at_lthr_is_100() {
        let s = hold(3600, None, Some(170));
        assert!(close(hr_tss(&s, &HR).unwrap(), 100.0, 1e-9));
        // Half an hour: 50. Harder: more than proportional.
        assert!(close(hr_tss(&s[..1800], &HR).unwrap(), 50.0, 1e-9));
        let hard = hold(1800, None, Some(185));
        assert!(hr_tss(&hard, &HR).unwrap() > 50.0 * (185.0 - 50.0) / (170.0 - 50.0));
        // Above max clamps to max; below resting counts 0.
        let over = hold(60, None, Some(250));
        let at_max = hold(60, None, Some(190));
        assert!(close(
            hr_tss(&over, &HR).unwrap(),
            hr_tss(&at_max, &HR).unwrap(),
            1e-12
        ));
        let low = hold(60, None, Some(40));
        assert_eq!(hr_tss(&low, &HR), Some(0.0));
    }

    #[test]
    fn hr_tss_hand_value() {
        // HRr = 0.5 for 3600 s: TRIMP = 60 × 0.5 × 0.64 × e^0.96 = 50.1446…
        // Reference (LTHR HRr = 120/140): 60 × 0.857142… × 0.64 × e^1.645714… = 170.6511…
        let s = hold(3600, None, Some(120));
        let trimp = 60.0 * 0.5 * 0.64 * 0.96f64.exp();
        let x: f64 = 120.0 / 140.0;
        let reference = 60.0 * x * 0.64 * (1.92 * x).exp();
        assert!(close(trimp, 50.1446, 1e-3) && close(reference, 170.6511, 1e-3));
        assert!(close(
            hr_tss(&s, &HR).unwrap(),
            trimp / reference * 100.0,
            1e-9
        ));
    }

    #[test]
    fn hr_tss_needs_a_minute_of_hr() {
        let mut s = hold(120, Some(200.0), None);
        assert_eq!(hr_tss(&s, &HR), None);
        for x in &mut s[..59] {
            x.hr_bpm = Some(170);
        }
        s[59].hr_bpm = Some(0); // strap not reporting: skipped
        assert_eq!(hr_tss(&s, &HR), None);
        s[60].hr_bpm = Some(170);
        assert!(close(hr_tss(&s, &HR).unwrap(), 100.0 / 60.0, 1e-9));
        assert_eq!(hr_tss(&[], &HR), None);
        let broken = HrProfile {
            max_bpm: 50.0,
            ..HR
        };
        assert_eq!(hr_tss(&s, &broken), None);
    }

    #[test]
    fn mean_max_windows() {
        let p = [100.0, 300.0, 200.0, 0.0, 400.0];
        for (window, best) in [
            (1, Some(400.0)),
            (2, Some(250.0)),
            (3, Some(200.0)),
            (5, Some(200.0)),
            (6, None),
            (0, None),
        ] {
            assert_eq!(mean_max(&p, window), best, "{window} s");
        }
        assert_eq!(mean_max(&[], 1), None);
    }

    #[test]
    fn small_profile() {
        let input = |samples, ftp_w, hr| AnalysisInput { samples, ftp_w, hr };
        // 90 s in 3 steps: 100 W, nothing recorded, then 300 W; FTP 200.
        let mut s = hold(30, Some(100.0), Some(120));
        s.extend(hold(30, None, None));
        s.extend(hold(30, Some(300.0), Some(190)));
        let p = ride_profile(&input(&s, Some(200.0), Some(HR)), 3).unwrap();
        assert!(!p.from_hr);
        assert_eq!(p.steps, [Some(ProfileStep { level: 0.5, zone: 0 }), None, Some(ProfileStep { level: 1.5, zone: 5 })]);
        // no FTP: heart rate, as a share of the reserve
        let p = ride_profile(&input(&s, None, Some(HR)), 3).unwrap();
        assert!(p.from_hr);
        assert_eq!(p.steps, [Some(ProfileStep { level: 0.5, zone: 0 }), None, Some(ProfileStep { level: 1.0, zone: 4 })]);
        assert_eq!(ride_profile(&input(&s, None, None), 3), None);
        assert_eq!(ride_profile(&input(&s[..2], Some(200.0), None), 3), None);
        // every second is in one step, also when they don't divide evenly
        assert_eq!(ride_profile(&input(&s[..31], Some(200.0), None), 4).unwrap().steps.len(), 4);
    }

    #[test]
    fn analyze_power_ride() {
        // 10 min: 5 min at 150 W (Z2 at FTP 200), 3 min at 200 W (Z4), 2 min at 300 W (Z6).
        let mut s = hold(300, Some(150.0), Some(130));
        s.extend(hold(180, Some(200.0), Some(160)));
        s.extend(hold(120, Some(300.0), Some(175)));
        let a = run(&s, Some(200.0), Some(HR));
        assert_eq!(a.version, ANALYSIS_VERSION);
        assert_eq!(a.zone_s, Some([0, 300, 0, 180, 0, 120]));
        assert_eq!(a.seiler_s, Some([300, 180, 120]));
        assert!(!a.hr_source);
        assert!(a.hr_tss.is_some());
        let durations: Vec<u32> = a.power_bests.iter().map(|b| b.duration_s).collect();
        assert_eq!(
            durations,
            BEST_DURATIONS_S
                .iter()
                .copied()
                .filter(|d| *d <= 600)
                .collect::<Vec<_>>()
        );
        let best = |d: u32| a.power_bests.iter().find(|b| b.duration_s == d).unwrap().watts;
        assert_eq!(best(1), 300.0);
        assert_eq!(best(120), 300.0);
        assert!(close(
            best(300),
            (120.0 * 300.0 + 180.0 * 200.0) / 300.0,
            1e-9
        ));
        assert!(close(
            best(600),
            (300.0 * 150.0 + 180.0 * 200.0 + 120.0 * 300.0) / 600.0,
            1e-9
        ));
    }

    #[test]
    fn analyze_dropouts_and_no_ftp() {
        // Missing power: 0 W in bests, skipped in zones. No FTP: no zones, Seiler from HR.
        let mut s = hold(10, Some(100.0), Some(175));
        s[5].power_w = None;
        s[6].power_w = Some(f64::NAN);
        let a = run(&s, Some(200.0), None);
        assert_eq!(a.zone_s.unwrap().iter().sum::<u32>(), 8);
        let best10 = a.power_bests.iter().find(|b| b.duration_s == 10).unwrap();
        assert!(close(best10.watts, 80.0, 1e-9));
        let a = run(&s, None, Some(HR));
        assert_eq!(a.zone_s, None);
        assert_eq!(a.seiler_s, Some([0, 0, 10])); // 175 is Z4 of %HRR (bounds 134 / 148 / 162 / 176)
        assert!(a.hr_source);
        assert!(!a.power_bests.is_empty());
        assert_eq!(a.hr_tss, None); // < 60 s
        let a = run(&s, Some(0.0), None);
        assert_eq!((a.zone_s, a.seiler_s, a.hr_source), (None, None, false));
    }

    #[test]
    fn analyze_hr_only() {
        // LTHR 170: Z1 ≤ 144.5, Z2 ≤ 170, Z3 above.
        let mut s = hold(100, None, Some(140));
        s.extend(hold(50, None, Some(170)));
        s.extend(hold(25, None, Some(171)));
        s.extend(hold(5, None, None));
        let a = run(&s, Some(200.0), Some(HR_LTHR));
        assert!(a.power_bests.is_empty());
        assert_eq!(a.zone_s, None);
        // HR zones (LTHR method, bounds 145 / 162 / 170 / 179): 140 → Z1, 170 → Z3, 171 → Z4
        assert_eq!(a.hr_zone_s, Some([100, 0, 50, 25, 0]));
        assert_eq!(
            a.seiler_s,
            Some([100, 50, 25]),
            "low = Z1+Z2, moderate = Z3, high = Z4+Z5"
        );
        assert!(a.hr_source);
        assert!(a.hr_tss.unwrap() > 0.0);
    }

    #[test]
    fn analyze_nothing() {
        let s = hold(100, None, None);
        let a = run(&s, Some(200.0), Some(HR));
        assert_eq!(
            a,
            RideAnalysis {
                version: ANALYSIS_VERSION,
                fields: ANALYSIS_VERSION,
                ..Default::default()
            }
        );
        let a = run(&[], None, None);
        assert_eq!(a.seiler_s, None);
    }

    #[test]
    fn serde_shape() {
        let a = RideAnalysis {
            version: 1,
            fields: 1,
            hr_tss: Some(42.0),
            power_bests: vec![Best {
                duration_s: 5,
                watts: 500.0,
            }],
            zone_s: Some([1, 2, 3, 4, 5, 6]),
            hr_zone_s: None,
            seiler_s: Some([3, 7, 11]),
            hr_source: false,
            ascent_m: Some(120.0),
            rider: RiderThen { ftp_w: Some(250.0), ..Default::default() },
            ..Default::default()
        };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["hrTss"], 42.0);
        assert_eq!(v["powerBests"][0]["durationS"], 5);
        assert_eq!(v["zoneS"][5], 6);
        assert_eq!(v["seilerS"][2], 11);
        assert_eq!(v["hrSource"], false);
        assert_eq!(serde_json::from_value::<RideAnalysis>(v).unwrap(), a);
    }
}
