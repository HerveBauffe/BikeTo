//! A simulated trainer and heart rate strap, for development without hardware.
//!
//! Plain models stepped by the caller (`src-tauri` runs them on a timer): no I/O, no clock.
//! The trainer follows the ERG target with a first-order lag; in free ride a simulated
//! rider puts out a steady power. Speed comes from a flat-road power model and the heart
//! rate drifts toward a value derived from power. Idea from croissant-ride's simulated
//! trainer (Arthurpfz/croissant-ride, Apache-2.0); the models here are our own.

use crate::ftms::BikeData;

/// Time constant of the trainer following a new target (s).
pub const POWER_LAG_S: f64 = 1.5;
/// Time constant of the heart rate drifting toward its target (s).
pub const HR_LAG_S: f64 = 30.0;
/// Mean simulated cadence (rpm).
pub const CADENCE_RPM: f64 = 88.0;
/// What the simulated rider puts out when the trainer is not in ERG (W).
pub const RIDER_W: f64 = 160.0;
/// Resting heart rate of the simulated rider (bpm).
pub const REST_BPM: f64 = 60.0;

/// What the trainer was last told to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Goal {
    /// ERG: hold this power.
    Erg(f64),
    /// Flat-road simulation: the rider decides.
    Free,
}

/// Move `current` toward `goal` over `dt_s` with time constant `tau_s` (first-order lag).
pub fn lag(current: f64, goal: f64, dt_s: f64, tau_s: f64) -> f64 {
    if tau_s <= 0.0 {
        return goal;
    }
    current + (goal - current) * (1.0 - (-dt_s.max(0.0) / tau_s).exp())
}

/// Steady speed on a flat road for `power_w` (85 kg rider and bike, CdA 0.32 m², Crr 0.004).
pub fn speed_kmh(power_w: f64) -> f64 {
    const MASS_KG: f64 = 85.0;
    const CDA: f64 = 0.32;
    const CRR: f64 = 0.004;
    const RHO: f64 = 1.225;
    let power = |v: f64| v * (CRR * MASS_KG * 9.81 + 0.5 * RHO * CDA * v * v);
    if power_w <= 0.0 {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, 40.0); // m/s; the power is increasing in v
    for _ in 0..50 {
        let mid = (lo + hi) / 2.0;
        if power(mid) < power_w { lo = mid } else { hi = mid }
    }
    lo * 3.6
}

/// The heart rate the simulated rider settles at for a steady `power_w`.
pub fn hr_target(power_w: f64) -> f64 {
    (REST_BPM + 0.45 * power_w.max(0.0)).min(195.0)
}

/// A small deterministic random generator (xorshift64*), so tests are repeatable.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    /// Uniform in [-1, 1).
    fn signed(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let x = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d);
        (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

/// The simulated trainer.
#[derive(Clone, Debug)]
pub struct Trainer {
    power_w: f64,
    cadence_offset: f64,
    rng: Rng,
}

impl Trainer {
    pub fn new(seed: u64) -> Self {
        Trainer { power_w: 0.0, cadence_offset: 0.0, rng: Rng::new(seed) }
    }

    /// The lagged power without measurement noise.
    pub fn power_w(&self) -> f64 {
        self.power_w
    }

    /// Advance by `dt_s` toward `goal` and return what the trainer reports.
    pub fn step(&mut self, goal: Goal, dt_s: f64) -> BikeData {
        let goal_w = match goal {
            Goal::Erg(w) => w.max(0.0),
            Goal::Free => RIDER_W,
        };
        self.power_w = lag(self.power_w, goal_w, dt_s, POWER_LAG_S);
        // cadence wanders slowly within ±4 rpm of the mean
        self.cadence_offset = (self.cadence_offset * 0.98 + self.rng.signed() * 0.6).clamp(-4.0, 4.0);
        let noise = self.rng.signed() * (2.0 + 0.015 * self.power_w);
        let power = (self.power_w + noise).max(0.0);
        BikeData {
            speed_kmh: Some(speed_kmh(self.power_w) as f32),
            cadence_rpm: Some((CADENCE_RPM + self.cadence_offset) as f32),
            power_w: Some(power.round().min(f64::from(i16::MAX)) as i16),
            hr_bpm: None,
        }
    }
}

impl Default for Trainer {
    fn default() -> Self {
        Self::new(0x5eed)
    }
}

/// The simulated heart rate strap.
#[derive(Clone, Debug)]
pub struct Heart {
    bpm: f64,
}

impl Default for Heart {
    fn default() -> Self {
        Heart { bpm: REST_BPM }
    }
}

impl Heart {
    /// Advance by `dt_s` at `power_w` and return the heart rate in bpm.
    pub fn step(&mut self, power_w: f64, dt_s: f64) -> u16 {
        self.bpm = lag(self.bpm, hr_target(power_w), dt_s, HR_LAG_S);
        self.bpm.round() as u16
    }

    pub fn bpm(&self) -> f64 {
        self.bpm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &mut Trainer, goal: Goal, seconds: f64) -> BikeData {
        let mut last = BikeData::default();
        for _ in 0..(seconds * 4.0) as usize {
            last = t.step(goal, 0.25);
        }
        last
    }

    #[test]
    fn lag_is_first_order() {
        assert_eq!(lag(0.0, 100.0, 0.0, 1.5), 0.0);
        assert!((lag(0.0, 100.0, 1.5, 1.5) - 63.2).abs() < 0.1, "one time constant ≈ 63 %");
        assert_eq!(lag(0.0, 100.0, 1.0, 0.0), 100.0);
        assert_eq!(lag(50.0, 100.0, -1.0, 1.5), 50.0, "no step back in time");
    }

    #[test]
    fn trainer_follows_erg_with_a_lag() {
        let mut t = Trainer::default();
        run(&mut t, Goal::Erg(100.0), 20.0);
        assert!((t.power_w() - 100.0).abs() < 0.5);
        // half a second after a step to 250 W the trainer is still well short of it
        run(&mut t, Goal::Erg(250.0), 0.5);
        assert!(t.power_w() > 100.0 && t.power_w() < 175.0, "{}", t.power_w());
        // and it settles within ~5 time constants
        let d = run(&mut t, Goal::Erg(250.0), 8.0);
        assert!((t.power_w() - 250.0).abs() < 2.0, "{}", t.power_w());
        let reported = f64::from(d.power_w.unwrap());
        assert!((reported - 250.0).abs() <= 2.0 + 0.015 * 250.0 + 1.0, "noise is bounded: {reported}");
    }

    #[test]
    fn free_ride_uses_the_rider_power_and_cadence_stays_near_88() {
        let mut t = Trainer::default();
        for _ in 0..400 {
            let d = t.step(Goal::Free, 0.25);
            let c = f64::from(d.cadence_rpm.unwrap());
            assert!((c - CADENCE_RPM).abs() <= 4.0, "{c}");
        }
        assert!((t.power_w() - RIDER_W).abs() < 0.5);
    }

    #[test]
    fn speed_grows_with_power() {
        assert_eq!(speed_kmh(0.0), 0.0);
        let s200 = speed_kmh(200.0);
        assert!((30.0..38.0).contains(&s200), "{s200}");
        assert!(speed_kmh(300.0) > s200 && s200 > speed_kmh(100.0));
    }

    #[test]
    fn heart_rate_drifts_toward_a_power_derived_value() {
        let mut h = Heart::default();
        let early = (0..10).map(|_| h.step(250.0, 1.0)).last().unwrap();
        assert!(early > 70 && early < 120, "still rising after 10 s: {early}");
        let settled = (0..300).map(|_| h.step(250.0, 1.0)).last().unwrap();
        assert!((f64::from(settled) - hr_target(250.0)).abs() <= 1.0);
        let recovering = (0..30).map(|_| h.step(0.0, 1.0)).last().unwrap();
        assert!(recovering < settled && f64::from(recovering) > REST_BPM);
        assert_eq!(hr_target(1000.0), 195.0);
    }
}
