//! Virtual shifting for free ride: a virtual 24-speed drivetrain.
//!
//! cadence × gear ratio × wheel circumference gives a virtual speed; the power
//! needed to ride that speed on a flat road (rolling resistance + aerodynamic
//! drag) becomes an ERG target. It therefore works with any FTMS trainer that
//! supports Set Target Power (`velo_ble::ftms::Target::Watts`); no simulation
//! grade is involved.
//!
//! Adapted from steffenr/zwo-trainer `ui/js/vshift.js` (MIT), see NOTICE.

use serde::{Deserialize, Serialize};

/// Wheel circumference in metres (700×25c).
pub const WHEEL_M: f64 = 2.105;
const RHO: f64 = 1.225;
const CDA: f64 = 0.32;
const CRR: f64 = 0.004;
const G: f64 = 9.81;
const DRIVETRAIN: f64 = 0.97;
const BIKE_KG: f64 = 9.0;

/// Lowest target sent, so the flywheel never locks.
pub const MIN_WATTS: i32 = 30;
/// Highest target sent.
pub const MAX_WATTS: i32 = 1500;
/// Below this cadence (rpm) the target is the floor `MIN_WATTS`.
pub const MIN_CADENCE: f64 = 15.0;

/// Scales the flat-road power: how hard the virtual road feels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

impl Difficulty {
    pub fn factor(self) -> f64 {
        match self {
            Difficulty::Easy => 0.8,
            Difficulty::Medium => 1.0,
            Difficulty::Hard => 1.25,
        }
    }
}

/// Virtual drivetrain settings.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftingConfig {
    /// Easiest ratio (chainring / cog).
    pub min_ratio: f64,
    /// Hardest ratio.
    pub max_ratio: f64,
    /// Number of gears (at least 2).
    pub gears: u8,
    /// Gear at the start of a ride, 1-based.
    pub start_gear: u8,
    pub difficulty: Difficulty,
}

impl Default for ShiftingConfig {
    fn default() -> Self {
        Self {
            min_ratio: 0.75,
            max_ratio: 5.0,
            gears: 24,
            start_gear: 16,
            difficulty: Difficulty::Medium,
        }
    }
}

/// Gear ratios spaced geometrically between `min_ratio` and `max_ratio`,
/// rounded to 2 decimals.
pub fn gear_table(cfg: &ShiftingConfig) -> Vec<f64> {
    let n = cfg.gears.max(2) as usize;
    let k = (cfg.max_ratio / cfg.min_ratio).powf(1.0 / (n - 1) as f64);
    (0..n)
        .map(|i| (cfg.min_ratio * k.powi(i as i32) * 100.0).round() / 100.0)
        .collect()
}

/// Virtual speed in km/h for a cadence (rpm) and a gear ratio.
pub fn virtual_speed_kmh(cadence_rpm: f64, ratio: f64) -> f64 {
    (cadence_rpm.max(0.0) / 60.0) * ratio * WHEEL_M * 3.6
}

/// Power (W) needed to ride `kmh` on a flat road for a rider of `rider_kg`.
pub fn flat_power(kmh: f64, rider_kg: f64, difficulty: Difficulty) -> f64 {
    let v = kmh / 3.6;
    let p = (CRR * (rider_kg + BIKE_KG) * G * v + 0.5 * RHO * CDA * v * v * v) / DRIVETRAIN;
    p * difficulty.factor()
}

/// ERG target (W) for the current cadence and gear, within `MIN_WATTS..=MAX_WATTS`.
pub fn target_watts(
    cadence_rpm: Option<f64>,
    ratio: f64,
    rider_kg: f64,
    difficulty: Difficulty,
) -> i32 {
    match cadence_rpm {
        Some(c) if c >= MIN_CADENCE => {
            let p = flat_power(virtual_speed_kmh(c, ratio), rider_kg, difficulty).round();
            (p as i32).clamp(MIN_WATTS, MAX_WATTS)
        }
        _ => MIN_WATTS,
    }
}

/// The current gear over a gear table.
#[derive(Clone, PartialEq, Debug)]
pub struct Gearbox {
    ratios: Vec<f64>,
    gear: usize,
}

impl Gearbox {
    pub fn new(cfg: &ShiftingConfig) -> Self {
        let ratios = gear_table(cfg);
        let gear = (cfg.start_gear.max(1) as usize - 1).min(ratios.len() - 1);
        Self { ratios, gear }
    }

    /// Current gear, 1-based (for display).
    pub fn gear(&self) -> u8 {
        (self.gear + 1) as u8
    }

    pub fn gear_count(&self) -> u8 {
        self.ratios.len() as u8
    }

    pub fn ratio(&self) -> f64 {
        self.ratios[self.gear]
    }

    pub fn ratios(&self) -> &[f64] {
        &self.ratios
    }

    /// Shift by `dir` gears (positive = harder). Returns false at the ends.
    pub fn shift(&mut self, dir: i32) -> bool {
        let n = (self.gear as i64 + dir as i64).clamp(0, self.ratios.len() as i64 - 1) as usize;
        let changed = n != self.gear;
        self.gear = n;
        changed
    }

    /// Select a gear (1-based), clamped to the table.
    pub fn set_gear(&mut self, gear: u8) {
        self.gear = (gear.max(1) as usize - 1).min(self.ratios.len() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_table_has_24_geometric_gears() {
        let t = gear_table(&ShiftingConfig::default());
        assert_eq!(t.len(), 24);
        assert_eq!(t[0], 0.75);
        assert_eq!(t[23], 5.0);
        assert!(t.windows(2).all(|w| w[1] > w[0]));
        // geometric: constant ratio between neighbours (up to rounding)
        let k = (5.0f64 / 0.75).powf(1.0 / 23.0);
        assert!((t[12] / t[11] - k).abs() < 0.01);
    }

    #[test]
    fn gear_table_needs_two_gears() {
        let t = gear_table(&ShiftingConfig {
            gears: 0,
            ..Default::default()
        });
        assert_eq!(t, vec![0.75, 5.0]);
    }

    #[test]
    fn virtual_speed() {
        // 90 rpm × 2.0 ratio × 2.105 m = 378.9 m/min = 22.734 km/h
        assert!((virtual_speed_kmh(90.0, 2.0) - 22.734).abs() < 1e-9);
        assert_eq!(virtual_speed_kmh(-5.0, 2.0), 0.0);
    }

    #[test]
    fn flat_power_known_value() {
        // 36 km/h = 10 m/s, 75 kg: (0.004·84·9.81·10 + 0.5·1.225·0.32·1000) / 0.97
        let expected = (0.004 * 84.0 * 9.81 * 10.0 + 0.5 * 1.225 * 0.32 * 1000.0) / 0.97;
        assert!((flat_power(36.0, 75.0, Difficulty::Medium) - expected).abs() < 1e-9);
        assert!((flat_power(36.0, 75.0, Difficulty::Hard) - expected * 1.25).abs() < 1e-9);
        assert!((flat_power(36.0, 75.0, Difficulty::Easy) - expected * 0.8).abs() < 1e-9);
    }

    #[test]
    fn target_watts_floor_and_cap() {
        use Difficulty::*;
        for (cadence, ratio, difficulty, watts) in [
            (None, 3.0, Medium, MIN_WATTS),
            (Some(10.0), 3.0, Medium, MIN_WATTS),
            (Some(20.0), 0.75, Medium, MIN_WATTS),
            (Some(200.0), 5.0, Hard, MAX_WATTS),
        ] {
            assert_eq!(target_watts(cadence, ratio, 75.0, difficulty), watts, "{cadence:?} rpm × {ratio}");
        }
        let mid = target_watts(Some(90.0), 2.5, 75.0, Medium);
        assert!((100..300).contains(&mid), "{mid}");
    }

    #[test]
    fn harder_gear_means_more_watts() {
        let cfg = ShiftingConfig::default();
        let t = gear_table(&cfg);
        let w: Vec<i32> = t
            .iter()
            .map(|&r| target_watts(Some(90.0), r, 75.0, Difficulty::Medium))
            .collect();
        assert!(w.windows(2).all(|p| p[1] >= p[0]));
        assert!(w[23] > w[10]);
    }

    #[test]
    fn gearbox_bounds() {
        let mut g = Gearbox::new(&ShiftingConfig::default());
        assert_eq!(g.gear(), 16);
        assert_eq!(g.gear_count(), 24);
        assert!(g.shift(1));
        assert_eq!(g.gear(), 17);
        assert!(g.shift(100));
        assert_eq!(g.gear(), 24);
        assert!(!g.shift(1));
        assert_eq!(g.ratio(), 5.0);
        assert!(g.shift(-100));
        assert_eq!(g.gear(), 1);
        assert!(!g.shift(-1));
        assert_eq!(g.ratio(), 0.75);
    }

    #[test]
    fn gearbox_start_gear_clamped() {
        for (start_gear, gear) in [(99, 24), (0, 1)] {
            let cfg = ShiftingConfig {
                start_gear,
                ..Default::default()
            };
            assert_eq!(Gearbox::new(&cfg).gear(), gear);
        }
    }
}
