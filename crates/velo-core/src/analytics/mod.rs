//! Training analytics (D-33). Pure, no I/O, deterministic:
//! "today" and the UTC offset are always passed in.
//!
//! - [`ride`]: per-ride analysis stored on the activity (hrTSS, power bests, zones).
//! - [`load`]: daily load series, CTL/ATL/TSB, Form %, monotony/strain, rest days.
//! - [`polarization`], [`power`] (curve, CP/W′), [`goals`].
//! - [`efforts`]: the hard efforts of a ride; [`aerobic`]: watts for a given heart rate.
//! - [`compare`]: a ride against an earlier one alike; [`verdict`]: a ride in a sentence.
//! - [`block`]: a finished training block, reviewed.
//! - [`insight`]: each load metric judged against its optimal range (D-57).
//! - [`stats`]: weekly, monthly and yearly totals (D-58).
//! - [`watch_hr`]: the watch's heart rate for a ride recorded without a strap (D-42).
//! - [`dashboard`]: everything above assembled for the Dashboard screen.
//!
//! Formulas are ported from Apex-Velo-Lab (MIT, credited in NOTICE). Dreeve (AGPL)
//! only contributed ideas (the band thresholds), no code.

pub mod aerobic;
pub mod block;
pub mod compare;
pub mod dashboard;
pub mod day;
pub mod efforts;
pub mod fit_import;
pub mod goals;
pub mod insight;
pub mod load;
pub mod polarization;
pub mod power;
pub mod workout_fit;
pub mod ride;
pub mod stats;
pub mod verdict;
pub mod watch_hr;

pub use dashboard::{Dashboard, FormNow, WeekSummary, dashboard};
pub use day::Day;
pub use goals::{GoalKind, GoalPace, GoalPeriod, GoalProgress, Goals, PaceStatus, Targets, goal_progress};
pub use insight::{Insight, Metric, Status};
pub use load::{DayLoad, Fitness, FormBand, RestDays, daily_loads, fitness_series, form_pct};
pub use polarization::{PolarModel, Polarization, polarization};
pub use power::{CpModel, CurvePoint, Fatigue, critical_power, fatigue, power_curve, power_curve_between};
pub use ride::{
    ANALYSIS_VERSION, AnalysisInput, BEST_DURATIONS_S, Best, HrProfile, ProfileStep, RideAnalysis, RideProfile,
    RiderThen, analyze, hr_tss, mean_max, ride_profile,
};
pub use stats::{SportFilter, Stats, stats};

#[cfg(test)]
pub(crate) mod testutil {
    use crate::activity::{Activity, NewActivity, Source, Sport};
    use crate::analytics::{Best, Day, DayLoad, RideAnalysis};
    use crate::ride::Sample;

    pub fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    /// The inputs of a bare activity: an indoor ride with nothing optional set.
    pub fn new_activity(id: &str, start_time_ms: i64, duration_s: u32) -> NewActivity {
        NewActivity {
            id: id.into(),
            now_ms: 1,
            start_time_ms,
            name: id.into(),
            source: Source::App,
            sport: Sport::IndoorCycling,
            workout_name: None,
            duration_s,
            ftp_w: None,
            planned_tss: None,
            rpe: None,
            notes: None,
            bike_id: None,
            hr: None,
            workout_id: None,
            session_id: None,
        }
    }

    /// A bare activity starting at local noon of `day` (UTC offset 0), with `tss`.
    pub fn act(id: &str, day: Day, tss: Option<f64>, moving_s: u32) -> Activity {
        let start = day.start_ms(0) + 12 * 3_600_000;
        let mut a = Activity::from_samples(new_activity(id, start, moving_s), &[]).unwrap();
        a.tss = tss;
        a.moving_s = moving_s;
        a
    }

    /// An analysis holding only the given `(duration_s, watts)` bests.
    pub fn bests(points: &[(u32, f64)]) -> RideAnalysis {
        RideAnalysis {
            power_bests: points
                .iter()
                .map(|&(duration_s, watts)| Best { duration_s, watts })
                .collect(),
            ..Default::default()
        }
    }

    /// Consecutive days with these loads.
    pub fn load_days(loads: &[f64]) -> Vec<DayLoad> {
        loads
            .iter()
            .enumerate()
            .map(|(i, &load)| DayLoad {
                date: Day(20_000 + i as i32),
                load,
                ..Default::default()
            })
            .collect()
    }

    pub fn sample(power: Option<f64>, hr: Option<u8>) -> Sample {
        Sample {
            t_s: 0,
            power_w: power,
            cadence_rpm: None,
            hr_bpm: hr,
            speed_kmh: None,
            target_w: None,
            segment: None,
        }
    }

    pub fn d(s: &str) -> Day {
        Day::parse(s).unwrap()
    }
}
