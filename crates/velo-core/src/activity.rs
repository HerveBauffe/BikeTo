//! Recorded activities: the stored record (D-09: `{id, updated_at, deleted}`)
//! and the summary metrics computed from the 1 Hz ride samples.
//!
//! Pure: ids and times are passed in by the caller. Each [`Sample`] counts as
//! one second of riding (the ride engine only records while running; skipped
//! workout seconds produce no sample), so `t_s` gaps are not missing time.
//!
//! NP / IF / TSS use the standard formulas (as in steffenr/zwo-trainer
//! `src-tauri/src/fit.rs`, MIT): NP = 4th-power mean of the 30 s rolling
//! average, missing power counted as 0 W; IF = NP / FTP;
//! TSS = s × NP × IF / (FTP × 3600) × 100.

use serde::{Deserialize, Deserializer, Serialize};

use crate::analytics::ride::{AnalysisInput, HrProfile, RideAnalysis, analyze};
use crate::ride::Sample;

/// Rolling window for normalized power (s).
pub const NP_WINDOW_S: usize = 30;
pub const RPE_MIN: u8 = 1;
pub const RPE_MAX: u8 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// Recorded by BikeTo.
    App,
    /// Imported from a FIT file.
    FitImport,
    /// Pulled from Garmin Connect.
    Garmin,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sport {
    #[default]
    IndoorCycling,
    /// Outdoor road ride (D-38).
    Cycling,
    GravelCycling,
    MountainBiking,
    Running,
    Walking,
    Swimming,
    Strength,
    Other,
}

impl Sport {
    /// Indoor, road, gravel and MTB: the cycling family (D-38).
    pub fn is_cycling(self) -> bool {
        matches!(
            self,
            Sport::IndoorCycling | Sport::Cycling | Sport::GravelCycling | Sport::MountainBiking
        )
    }

    /// A cycling sport ridden outdoors.
    pub fn is_outdoor_cycling(self) -> bool {
        self.is_cycling() && self != Sport::IndoorCycling
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActivityError {
    /// RPE outside 1–10.
    InvalidRpe(u8),
}

impl std::fmt::Display for ActivityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActivityError::InvalidRpe(v) => {
                write!(f, "RPE must be between {RPE_MIN} and {RPE_MAX}, got {v}")
            }
        }
    }
}

impl std::error::Error for ActivityError {}

/// Check an RPE value (1–10).
pub fn validate_rpe(rpe: u8) -> Result<u8, ActivityError> {
    if (RPE_MIN..=RPE_MAX).contains(&rpe) {
        Ok(rpe)
    } else {
        Err(ActivityError::InvalidRpe(rpe))
    }
}

fn de_rpe<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    Option::<u8>::deserialize(d)?
        .map(validate_rpe)
        .transpose()
        .map_err(serde::de::Error::custom)
}

/// Summary metrics of a ride. `None` when the data is missing (no power
/// sensor, no HR strap, no FTP…).
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// Seconds recorded (one per sample).
    pub moving_s: u32,
    /// Speed integrated over time; `None` when no sample has a speed.
    pub distance_m: Option<f64>,
    pub avg_power_w: Option<f64>,
    pub max_power_w: Option<f64>,
    pub np_w: Option<f64>,
    #[serde(rename = "if")]
    pub intensity_factor: Option<f64>,
    pub tss: Option<f64>,
    pub avg_cadence_rpm: Option<f64>,
    pub max_cadence_rpm: Option<f64>,
    pub avg_hr_bpm: Option<f64>,
    pub max_hr_bpm: Option<u8>,
    pub avg_speed_kmh: Option<f64>,
    pub max_speed_kmh: Option<f64>,
    /// Mechanical work (kJ).
    pub kj: f64,
}

/// Running sum/count/max of an optional series.
#[derive(Default)]
struct Stat {
    sum: f64,
    n: u32,
    max: f64,
}

impl Stat {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v {
            self.sum += v;
            self.n += 1;
            self.max = self.max.max(v);
        }
    }
    fn avg(&self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / self.n as f64)
    }
    fn max(&self) -> Option<f64> {
        (self.n > 0).then_some(self.max)
    }
}

/// Normalized power: 30 s rolling average, 4th-power mean, 4th root.
/// Missing power counts as 0 W. `None` under 30 samples.
pub fn normalized_power(samples: &[Sample]) -> Option<f64> {
    let p: Vec<f64> = samples.iter().map(sample_power).collect();
    if p.len() < NP_WINDOW_S {
        return None;
    }
    let mut window: f64 = p[..NP_WINDOW_S].iter().sum();
    let mut sum4 = (window / NP_WINDOW_S as f64).powi(4);
    for i in NP_WINDOW_S..p.len() {
        window += p[i] - p[i - NP_WINDOW_S];
        sum4 += (window / NP_WINDOW_S as f64).powi(4);
    }
    let n = (p.len() - NP_WINDOW_S + 1) as f64;
    Some((sum4 / n).powf(0.25))
}

/// IF and TSS from NP, FTP and the duration in seconds.
pub fn intensity_and_tss(np_w: f64, ftp_w: f64, duration_s: f64) -> Option<(f64, f64)> {
    if ftp_w <= 0.0 || !ftp_w.is_finite() {
        return None;
    }
    let intensity = np_w / ftp_w;
    let tss = duration_s * np_w * intensity / (ftp_w * 3600.0) * 100.0;
    Some((intensity, tss))
}

fn sample_power(s: &Sample) -> f64 {
    s.power_w.filter(|p| p.is_finite()).unwrap_or(0.0).max(0.0)
}

/// Compute the summary metrics. Each sample is one second. Power, cadence
/// and speed averages ignore missing values (`None`); HR and cadence
/// averages also ignore zeros (strap or crank not reporting). `ftp_w <= 0`
/// leaves IF and TSS empty.
pub fn summarize(samples: &[Sample], ftp_w: f64) -> Summary {
    let mut power = Stat::default();
    let mut cadence = Stat::default();
    let mut hr = Stat::default();
    let mut speed = Stat::default();
    let mut dist_m = 0.0;
    let mut kj = 0.0;
    for s in samples {
        let p = s.power_w.filter(|p| p.is_finite()).map(|p| p.max(0.0));
        power.add(p);
        kj += p.unwrap_or(0.0) / 1000.0;
        cadence.add(s.cadence_rpm.filter(|c| c.is_finite() && *c > 0.0));
        hr.add(s.hr_bpm.filter(|h| *h > 0).map(f64::from));
        let v = s.speed_kmh.filter(|v| v.is_finite()).map(|v| v.max(0.0));
        speed.add(v);
        dist_m += v.unwrap_or(0.0) / 3.6;
    }
    let moving_s = samples.len() as u32;
    let np_w = normalized_power(samples).filter(|_| power.n > 0);
    let if_tss = np_w.and_then(|np| intensity_and_tss(np, ftp_w, moving_s as f64));
    Summary {
        moving_s,
        distance_m: (speed.n > 0).then_some(dist_m),
        avg_power_w: power.avg(),
        max_power_w: power.max(),
        np_w,
        intensity_factor: if_tss.map(|x| x.0),
        tss: if_tss.map(|x| x.1),
        avg_cadence_rpm: cadence.avg(),
        max_cadence_rpm: cadence.max(),
        avg_hr_bpm: hr.avg(),
        max_hr_bpm: hr.max().map(|h| h as u8),
        avg_speed_kmh: speed.avg(),
        max_speed_kmh: speed.max(),
        kj: if power.n > 0 { kj } else { 0.0 },
    }
}

/// A stored activity (one JSON file per record under sync, D-09).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    /// ULID, generated by the caller.
    pub id: String,
    /// Last modification (ms since the Unix epoch).
    pub updated_at: i64,
    /// Tombstone.
    #[serde(default)]
    pub deleted: bool,
    /// Ride start (ms since the Unix epoch).
    pub start_time: i64,
    pub name: String,
    pub source: Source,
    pub sport: Sport,
    pub workout_name: Option<String>,
    /// Elapsed wall time, pauses included (s).
    pub duration_s: u32,
    /// Time spent riding (s).
    pub moving_s: u32,
    pub distance_m: Option<f64>,
    pub avg_power_w: Option<f64>,
    pub max_power_w: Option<f64>,
    pub np_w: Option<f64>,
    #[serde(rename = "if")]
    pub intensity_factor: Option<f64>,
    pub tss: Option<f64>,
    pub avg_cadence_rpm: Option<f64>,
    pub max_cadence_rpm: Option<f64>,
    pub avg_hr_bpm: Option<f64>,
    pub max_hr_bpm: Option<u8>,
    pub kj: f64,
    /// Estimated TSS of the planned workout, when there was one.
    pub planned_tss: Option<f64>,
    /// FTP at the time of the ride.
    pub ftp_w: Option<f64>,
    /// Perceived effort, 1–10 (D-23).
    #[serde(default, deserialize_with = "de_rpe")]
    pub rpe: Option<u8>,
    pub notes: Option<String>,
    /// Bike used, for component wear.
    pub bike_id: Option<String>,
    /// Per-ride analysis (D-33): computed when the ride is saved or imported,
    /// recomputed from the FIT when missing or older than `ANALYSIS_VERSION`.
    /// Records stored before D-33 read it as `None`.
    #[serde(default)]
    pub analysis: Option<RideAnalysis>,
    /// Library workout ridden, when any (D-35).
    #[serde(default)]
    pub workout_id: Option<String>,
    /// Planned session ridden from the calendar or Home (D-35).
    #[serde(default)]
    pub session_id: Option<String>,
    /// The same activity on Garmin Connect (pulled or linked, D-42).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garmin_id: Option<i64>,
    /// The bike last set from Garmin's gear (D-60): a bike the rider picks afterwards stays
    /// until the gear changes on Garmin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garmin_bike: Option<String>,
    /// A ride recorded in BikeTo without heart rate, linked to its watch recording (D-42):
    /// `true` once the watch's heart rate is in its FIT file, `false` when the watch has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_hr: Option<bool>,
}

/// Metadata for [`Activity::from_samples`].
#[derive(Clone, PartialEq, Debug)]
pub struct NewActivity {
    pub id: String,
    /// Becomes `updated_at`.
    pub now_ms: i64,
    pub start_time_ms: i64,
    pub name: String,
    pub source: Source,
    pub sport: Sport,
    pub workout_name: Option<String>,
    /// Elapsed wall time (s); raised to the moving time if smaller.
    pub duration_s: u32,
    pub ftp_w: Option<f64>,
    pub planned_tss: Option<f64>,
    pub rpe: Option<u8>,
    pub notes: Option<String>,
    pub bike_id: Option<String>,
    /// Heart-rate anchors for hrTSS and HR-based Seiler zones (D-33).
    pub hr: Option<HrProfile>,
    /// Library workout ridden, when any.
    pub workout_id: Option<String>,
    /// Planned session ridden, when any.
    pub session_id: Option<String>,
}

impl Activity {
    /// Build an activity from recorded samples and metadata.
    pub fn from_samples(meta: NewActivity, samples: &[Sample]) -> Result<Self, ActivityError> {
        let rpe = meta.rpe.map(validate_rpe).transpose()?;
        let s = summarize(samples, meta.ftp_w.unwrap_or(0.0));
        let analysis = analyze(&AnalysisInput {
            samples,
            ftp_w: meta.ftp_w,
            hr: meta.hr,
        });
        Ok(Activity {
            id: meta.id,
            updated_at: meta.now_ms,
            deleted: false,
            start_time: meta.start_time_ms,
            name: meta.name,
            source: meta.source,
            sport: meta.sport,
            workout_name: meta.workout_name,
            duration_s: meta.duration_s.max(s.moving_s),
            moving_s: s.moving_s,
            distance_m: s.distance_m,
            avg_power_w: s.avg_power_w,
            max_power_w: s.max_power_w,
            np_w: s.np_w,
            intensity_factor: s.intensity_factor,
            tss: s.tss,
            avg_cadence_rpm: s.avg_cadence_rpm,
            max_cadence_rpm: s.max_cadence_rpm,
            avg_hr_bpm: s.avg_hr_bpm,
            max_hr_bpm: s.max_hr_bpm,
            kj: s.kj,
            planned_tss: meta.planned_tss,
            ftp_w: meta.ftp_w.filter(|f| *f > 0.0),
            rpe,
            notes: meta.notes,
            bike_id: meta.bike_id,
            analysis: Some(analysis),
            workout_id: meta.workout_id,
            session_id: meta.session_id,
            garmin_id: None,
            garmin_bike: None,
            watch_hr: None,
        })
    }

    /// Re-derive the FTP-dependent summary fields (`ftpW`, `np`, `if`, `tss`) and the
    /// analysis from the samples, keeping the rest of the record. `ftp_w` is the FTP to
    /// use; `None` for activities counted through hrTSS only.
    pub fn reanalyze(&mut self, samples: &[Sample], ftp_w: Option<f64>, hr: Option<HrProfile>) {
        let s = summarize(samples, ftp_w.unwrap_or(0.0));
        self.np_w = s.np_w;
        self.intensity_factor = s.intensity_factor;
        self.tss = s.tss;
        self.ftp_w = ftp_w.filter(|f| *f > 0.0);
        self.analysis = Some(analyze(&AnalysisInput { samples, ftp_w, hr }));
    }

    /// Take the average and maximum heart rate from `samples`.
    pub fn set_heart_rate(&mut self, samples: &[Sample]) {
        let s = summarize(samples, 0.0);
        self.avg_hr_bpm = s.avg_hr_bpm;
        self.max_hr_bpm = s.max_hr_bpm;
    }

    /// Store the ascent and the rider's values read from the FIT file on the analysis, which
    /// [`Self::from_samples`] and [`Self::reanalyze`] build without it.
    pub fn set_file_values(&mut self, file: &crate::analytics::fit_import::Decoded) {
        if let Some(a) = &mut self.analysis {
            a.ascent_m = file.ascent_m;
            a.rider = file.rider;
        }
    }

    /// The FTP-dependent fields without the samples (an activity without its FIT file):
    /// `ftpW`, `if` and `tss` from the stored `np` and moving time. Needs an `np`; the
    /// analysis is left alone. Returns whether anything changed.
    pub fn rederive_load(&mut self, ftp_w: Option<f64>) -> bool {
        let Some(np) = self.np_w else { return false };
        let ftp = ftp_w.filter(|f| *f > 0.0);
        let (i, t) = match ftp.and_then(|f| intensity_and_tss(np, f, self.moving_s as f64)) {
            Some((i, t)) => (Some(i), Some(t)),
            None => (None, None),
        };
        let changed = self.ftp_w != ftp || self.intensity_factor != i || self.tss != t;
        self.ftp_w = ftp;
        self.intensity_factor = i;
        self.tss = t;
        changed
    }

    /// Copy the analysis-derived fields (`ftpW`, `np`, `if`, `tss`, `analysis`) of `from`
    /// (a re-analysed copy), leaving every edited field of `self` as it is.
    pub fn take_analysis_of(&mut self, from: &Activity) {
        self.ftp_w = from.ftp_w;
        self.np_w = from.np_w;
        self.intensity_factor = from.intensity_factor;
        self.tss = from.tss;
        self.analysis = from.analysis.clone();
    }

    /// Training load (D-33): `tss` (power + FTP), else the analysis' hrTSS, else
    /// `None` (counted as 0 and flagged "no load" by the analytics).
    pub fn load(&self) -> Option<f64> {
        self.tss
            .or_else(|| self.analysis.as_ref().and_then(|a| a.hr_tss))
            .filter(|l| l.is_finite() && *l >= 0.0)
    }

    /// Check the invariants (RPE range).
    pub fn validate(&self) -> Result<(), ActivityError> {
        self.rpe.map(validate_rpe).transpose().map(|_| ())
    }

    /// Set (or clear) the RPE and bump `updated_at`.
    pub fn set_rpe(&mut self, rpe: Option<u8>, now_ms: i64) -> Result<(), ActivityError> {
        self.rpe = rpe.map(validate_rpe).transpose()?;
        self.updated_at = now_ms;
        Ok(())
    }

    /// Mark as deleted (tombstone) and bump `updated_at`.
    pub fn delete(&mut self, now_ms: i64) {
        self.deleted = true;
        self.updated_at = now_ms;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::analytics::testutil::{self, new_activity};

    pub fn sample(t: u32, p: Option<f64>) -> Sample {
        Sample {
            t_s: t,
            power_w: p,
            cadence_rpm: Some(90.0),
            hr_bpm: Some(140),
            speed_kmh: Some(36.0),
            target_w: p.map(|p| p as i32),
            segment: Some(0),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// `n` seconds at 200 W.
    fn steady(n: u32) -> Vec<Sample> {
        (0..n).map(|t| sample(t, Some(200.0))).collect()
    }

    pub fn meta() -> NewActivity {
        NewActivity {
            now_ms: 1_800_000_000_000,
            name: "Sweet spot".into(),
            workout_name: Some("SST 3x10".into()),
            ftp_w: Some(200.0),
            planned_tss: Some(95.0),
            rpe: Some(7),
            ..new_activity("01JD0000000000000000000000", 1_799_999_000_000, 3700)
        }
    }

    /// A minute at 200 W, built from [`meta`].
    fn minute() -> Activity {
        Activity::from_samples(meta(), &steady(60)).unwrap()
    }

    #[test]
    fn rederive_load_without_samples() {
        let mut a = minute();
        a.np_w = Some(200.0);
        a.moving_s = 1800;
        a.ftp_w = Some(50.0);
        a.tss = Some(999.0);
        a.intensity_factor = Some(4.0);
        assert!(a.rederive_load(Some(250.0)));
        assert!(close(a.intensity_factor.unwrap(), 200.0 / 250.0));
        assert!(close(a.tss.unwrap(), 1800.0 * 200.0 * (200.0 / 250.0) / (250.0 * 3600.0) * 100.0));
        assert_eq!(a.ftp_w, Some(250.0));
        assert!(!a.rederive_load(Some(250.0)), "unchanged");
        assert!(a.rederive_load(None) && a.tss.is_none() && a.ftp_w.is_none());
        a.np_w = None;
        assert!(!a.rederive_load(Some(250.0)), "no NP: nothing to derive");
    }

    #[test]
    fn constant_hour_at_ftp() {
        let m = summarize(&steady(3600), 200.0);
        assert_eq!(m.moving_s, 3600);
        assert!(close(m.np_w.unwrap(), 200.0));
        assert!(close(m.intensity_factor.unwrap(), 1.0));
        assert!(close(m.tss.unwrap(), 100.0));
        assert!(close(m.avg_power_w.unwrap(), 200.0));
        assert!(close(m.max_power_w.unwrap(), 200.0));
        assert!(close(m.kj, 720.0));
        assert!(close(m.distance_m.unwrap(), 36_000.0));
        assert!(close(m.avg_hr_bpm.unwrap(), 140.0));
        assert_eq!(m.max_hr_bpm, Some(140));
        assert!(close(m.avg_cadence_rpm.unwrap(), 90.0));
    }

    #[test]
    fn np_weights_variability() {
        // 1 min on / 1 min off, 250/150 W: NP above the 200 W average.
        let s: Vec<_> = (0..1200)
            .map(|t| sample(t, Some(if t % 120 < 60 { 250.0 } else { 150.0 })))
            .collect();
        let m = summarize(&s, 250.0);
        assert!(close(m.avg_power_w.unwrap(), 200.0));
        let np = m.np_w.unwrap();
        assert!(np > 200.0 && np < 250.0, "np = {np}");
        let (i, tss) = intensity_and_tss(np, 250.0, 1200.0).unwrap();
        assert!(close(m.tss.unwrap(), tss) && close(m.intensity_factor.unwrap(), i));
    }

    #[test]
    fn gaps_and_missing_values() {
        let mut s = steady(120);
        // dropouts: no power, no HR, no cadence, no speed
        for x in &mut s[60..90] {
            x.power_w = None;
            x.hr_bpm = None;
            x.cadence_rpm = Some(0.0);
            x.speed_kmh = None;
        }
        // a skip in the workout: t_s jumps, still one second per sample
        for (i, x) in s.iter_mut().enumerate().skip(90) {
            x.t_s = 600 + i as u32;
        }
        let m = summarize(&s, 200.0);
        assert_eq!(m.moving_s, 120);
        assert!(close(m.avg_power_w.unwrap(), 200.0)); // missing excluded
        assert!(close(m.kj, 90.0 * 200.0 / 1000.0));
        assert!(m.np_w.unwrap() < 200.0); // missing counts as 0 W in NP
        assert!(close(m.avg_hr_bpm.unwrap(), 140.0));
        assert!(close(m.avg_cadence_rpm.unwrap(), 90.0));
        assert!(close(m.distance_m.unwrap(), 90.0 * 10.0));
    }

    #[test]
    fn empty_and_sensorless() {
        let m = summarize(&[], 200.0);
        assert_eq!(m, Summary::default());
        let s = vec![testutil::sample(None, None); 100];
        let m = summarize(&s, 200.0);
        assert_eq!(m.moving_s, 100);
        assert_eq!(m.np_w, None);
        assert_eq!(m.tss, None);
        assert_eq!(m.distance_m, None);
        assert_eq!(m.avg_hr_bpm, None);
        // short ride: no NP under 30 s; no FTP: no IF/TSS
        assert_eq!(summarize(&steady(20), 200.0).np_w, None);
        let m = summarize(&steady(60), 0.0);
        assert!(m.np_w.is_some() && m.tss.is_none() && m.intensity_factor.is_none());
    }

    #[test]
    fn rpe_validation() {
        assert_eq!(validate_rpe(1), Ok(1));
        assert_eq!(validate_rpe(10), Ok(10));
        assert_eq!(validate_rpe(0), Err(ActivityError::InvalidRpe(0)));
        assert_eq!(validate_rpe(11), Err(ActivityError::InvalidRpe(11)));

        let mut bad = meta();
        bad.rpe = Some(0);
        assert!(Activity::from_samples(bad, &steady(60)).is_err());

        let mut a = minute();
        assert!(a.set_rpe(Some(11), 5).is_err());
        assert_eq!(a.rpe, Some(7));
        a.set_rpe(Some(3), 5).unwrap();
        assert_eq!((a.rpe, a.updated_at), (Some(3), 5));
        a.set_rpe(None, 6).unwrap();
        assert_eq!(a.rpe, None);

        a.rpe = Some(42);
        assert!(a.validate().is_err());
        let json = serde_json::to_string(&a).unwrap();
        assert!(serde_json::from_str::<Activity>(&json).is_err());
    }

    #[test]
    fn builds_from_samples() {
        let s = steady(3600);
        let mut a = Activity::from_samples(meta(), &s).unwrap();
        assert_eq!(a.updated_at, 1_800_000_000_000);
        assert!(!a.deleted);
        assert_eq!(a.duration_s, 3700);
        assert_eq!(a.moving_s, 3600);
        assert!(close(a.tss.unwrap(), 100.0));
        let mut short = meta();
        short.duration_s = 10;
        assert_eq!(Activity::from_samples(short, &s).unwrap().duration_s, 3600);
        a.delete(9);
        assert!(a.deleted && a.updated_at == 9);
    }

    #[test]
    fn serde_shape() {
        let a = minute();
        let v = serde_json::to_value(&a).unwrap();
        #[rustfmt::skip]
        let keys = [
            "id", "updatedAt", "deleted", "startTime", "name", "source", "sport",
            "workoutName", "durationS", "movingS", "distanceM", "avgPowerW",
            "maxPowerW", "npW", "if", "tss", "avgCadenceRpm", "maxCadenceRpm",
            "avgHrBpm", "maxHrBpm", "kj", "plannedTss", "ftpW", "rpe", "notes",
            "bikeId", "analysis",
        ];
        for key in keys {
            assert!(v.get(key).is_some(), "missing {key}");
        }
        assert_eq!(v["source"], "app");
        assert_eq!(v["sport"], "indoorCycling");
        assert_eq!(v["rpe"], 7);
        assert_eq!(v["notes"], serde_json::Value::Null);
        let back: Activity = serde_json::from_value(v).unwrap();
        assert_eq!(back, a);
        assert_eq!(
            serde_json::to_string(&Source::FitImport).unwrap(),
            "\"fitImport\""
        );
    }

    #[test]
    fn analysis_and_load() {
        let s = steady(3600);
        let mut m = meta();
        m.hr = Some(HrProfile {
            max_bpm: 190.0,
            resting_bpm: 50.0,
            lthr_bpm: 140.0,
            ..Default::default()
        });
        let a = Activity::from_samples(m.clone(), &s).unwrap();
        let an = a.analysis.as_ref().unwrap();
        assert!(close(an.hr_tss.unwrap(), 100.0)); // an hour at LTHR
        assert_eq!(an.zone_s, Some([0, 0, 0, 3600, 0, 0]));
        assert!(close(an.power_bests.last().unwrap().watts, 200.0));
        // tss first
        assert!(close(a.load().unwrap(), 100.0));
        let mut b = a.clone();
        b.tss = None;
        b.analysis.as_mut().unwrap().hr_tss = Some(42.0);
        assert_eq!(b.load(), Some(42.0));
        b.analysis = None;
        assert_eq!(b.load(), None);
        b.tss = Some(f64::NAN);
        assert_eq!(b.load(), None);
        // No FTP, no HR profile: no load.
        m.ftp_w = None;
        m.hr = None;
        let c = Activity::from_samples(m, &s).unwrap();
        assert_eq!(c.load(), None);
        assert!(c.analysis.unwrap().zone_s.is_none());
    }

    #[test]
    fn garmin_id_is_optional_and_camel_case() {
        let mut a = minute();
        let v = serde_json::to_value(&a).unwrap();
        assert!(v.get("garminId").is_none(), "skipped when absent");
        assert_eq!(serde_json::from_value::<Activity>(v).unwrap().garmin_id, None);
        a.garmin_id = Some(25_152_043_931);
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["garminId"], 25_152_043_931_i64);
        assert_eq!(serde_json::from_value::<Activity>(v).unwrap(), a);
    }

    #[test]
    fn old_json_without_analysis() {
        let a = minute();
        let mut v = serde_json::to_value(&a).unwrap();
        v.as_object_mut().unwrap().remove("analysis");
        let old: Activity = serde_json::from_value(v).unwrap();
        assert_eq!(old.analysis, None);
        assert_eq!(
            Activity {
                analysis: a.analysis.clone(),
                ..old
            },
            a
        );
    }
}
