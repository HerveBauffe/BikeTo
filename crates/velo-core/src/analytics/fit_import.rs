//! FIT activity import (D-33): decode a `.fit` file into the activity
//! header fields and 1 Hz [`Sample`]s that [`crate::activity`] works with.
//!
//! Decoding is done by `fitparser` (MIT). This module only interprets the
//! messages:
//!
//! - **Records** are put on a 1 s grid. Between two consecutive record
//!   timestamps, every whole second holds the earlier record's values when
//!   the gap is ≤ [`MAX_FILL_GAP_S`]; a longer gap is a pause and produces no
//!   samples. `t_s` then runs 0..n without holes, so each sample is one second
//!   of riding (see the top of `activity.rs`). Records sharing a timestamp are
//!   merged field by field, the last value present winning (some recorders
//!   split power and heart rate into separate records).
//! - **Values**: speed prefers `enhanced_speed` over `speed` (m/s → km/h).
//!   Invalid values are dropped by `fitparser`; raw sentinels (0xFF, 0xFFFF…)
//!   and implausible values are dropped here as well.
//! - **Session**: the first session gives the sport and start time; elapsed
//!   times and distances are summed over all sessions (multisport files).
//!   Without a session, start = first record, duration = record span,
//!   distance = last record `distance`, else integrated speed.
//! - **Name**: workout `wkt_name`, else session or sport-message `name`.
//! - **Threshold power**: session `threshold_power`, else zones_target
//!   `functional_threshold_power`. Maximum and threshold heart rate: zones_target, else
//!   time_in_zone. Weight: user_profile.
//! - **Ascent**: `total_ascent` summed over the sessions, else from the record
//!   altitudes ([`climbed`]).
//!
//! Chained FIT files (several headers in one file) are decoded one after the
//! other; trailing bytes after the last complete file (padding) are ignored.
//! The header CRC is not checked (some writers get it wrong; the file CRC
//! covers the header anyway), the file CRC is.

use std::collections::HashSet;

use fitparser::de::{DecodeOption, from_bytes_with_options};
use fitparser::profile::MesgNum;
use fitparser::{ErrorKind, FitDataRecord, Value};

use crate::activity::Sport;
use crate::analytics::ride::RiderThen;
use crate::analytics::workout_fit::Lap;
use crate::threshold::Metric;
use crate::ride::Sample;

/// Longest gap between records (s) filled by holding the last values.
/// Longer gaps are pauses.
pub const MAX_FILL_GAP_S: i64 = 10;

/// Altitude changes under this (m) are noise.
const MIN_CLIMB_M: f64 = 2.0;

const MAX_POWER_W: f64 = 4000.0;
const MAX_CADENCE_RPM: f64 = 250.0;
const MAX_SPEED_KMH: f64 = 200.0;

/// A decoded activity file.
#[derive(Clone, PartialEq, Debug)]
pub struct Decoded {
    /// Activity start (ms since the Unix epoch).
    pub start_time_ms: i64,
    pub sport: Sport,
    pub name: Option<String>,
    /// The workout's `wkt_name`, when the file was recorded doing one (a pushed plan
    /// session carries its title): kept apart from `name`, which a caller may replace.
    pub workout_name: Option<String>,
    /// Elapsed time, pauses included (s).
    pub duration_s: u32,
    pub distance_m: Option<f64>,
    /// 1 Hz grid, pauses removed, `t_s` = 0..n. Target and segment are `None`.
    pub samples: Vec<Sample>,
    /// The rider's values that day; the FTP is the threshold power.
    pub rider: RiderThen,
    /// Metres climbed; `None` without a session value or any altitude.
    pub ascent_m: Option<f64>,
    /// Laps as ranges of `samples` (end exclusive); empty when the file has none.
    pub laps: Vec<Lap>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ImportError {
    /// The bytes are not a FIT file (no `.FIT` header).
    NotFit,
    /// A FIT file that could not be decoded (bad checksum, truncated…).
    Corrupt(String),
    /// A FIT file of another kind (workout, settings, monitoring…).
    NotActivity(String),
    /// An activity file without any timestamped record.
    NoRecords,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NotFit => write!(f, "not a FIT file"),
            ImportError::Corrupt(why) => write!(f, "corrupt FIT file: {why}"),
            ImportError::NotActivity(kind) => {
                write!(f, "not an activity FIT file (file type: {kind})")
            }
            ImportError::NoRecords => write!(f, "the FIT file has no recorded data"),
        }
    }
}

impl std::error::Error for ImportError {}

/// One FIT record message, as read (timestamp in s since the Unix epoch).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct RawRecord {
    pub t: i64,
    pub power_w: Option<f64>,
    pub cadence_rpm: Option<f64>,
    pub hr_bpm: Option<u8>,
    pub speed_kmh: Option<f64>,
    pub distance_m: Option<f64>,
    pub altitude_m: Option<f64>,
}

impl RawRecord {
    /// Overwrite with the fields present in `later`.
    fn merge(&mut self, later: &RawRecord) {
        self.power_w = later.power_w.or(self.power_w);
        self.cadence_rpm = later.cadence_rpm.or(self.cadence_rpm);
        self.hr_bpm = later.hr_bpm.or(self.hr_bpm);
        self.speed_kmh = later.speed_kmh.or(self.speed_kmh);
        self.distance_m = later.distance_m.or(self.distance_m);
        self.altitude_m = later.altitude_m.or(self.altitude_m);
    }

    fn sample(&self, t_s: u32) -> Sample {
        Sample {
            t_s,
            power_w: self.power_w,
            cadence_rpm: self.cadence_rpm,
            hr_bpm: self.hr_bpm,
            speed_kmh: self.speed_kmh,
            target_w: None,
            segment: None,
        }
    }
}

/// Sort and merge records, then build the 1 Hz grid.
#[cfg(test)]
pub(crate) fn resample(records: &[RawRecord]) -> Vec<Sample> {
    resample_timed(records).0
}

/// [`resample`], also returning the timestamp (s) of every grid sample.
fn resample_timed(records: &[RawRecord]) -> (Vec<Sample>, Vec<i64>) {
    let mut recs = records.to_vec();
    recs.sort_by_key(|r| r.t); // stable: same-second records keep file order
    let mut merged: Vec<RawRecord> = Vec::with_capacity(recs.len());
    for r in recs {
        match merged.last_mut() {
            Some(last) if last.t == r.t => last.merge(&r),
            _ => merged.push(r),
        }
    }
    let mut out = Vec::with_capacity(merged.len());
    let mut times = Vec::with_capacity(merged.len());
    for (i, r) in merged.iter().enumerate() {
        let hold = match merged.get(i + 1) {
            Some(next) if next.t - r.t <= MAX_FILL_GAP_S => next.t - r.t,
            _ => 1,
        };
        for k in 0..hold {
            out.push(r.sample(out.len() as u32));
            times.push(r.t + k);
        }
    }
    (out, times)
}

/// Metres climbed over the records' altitudes. Changes smaller than
/// [`MIN_CLIMB_M`] are noise: they move neither the total nor the reference
/// altitude. `None` without any altitude.
fn climbed(records: &[RawRecord]) -> Option<f64> {
    let mut points: Vec<(i64, f64)> = records
        .iter()
        .filter_map(|r| Some((r.t, r.altitude_m?)))
        .collect();
    points.sort_by_key(|p| p.0);
    let mut reference = points.first()?.1;
    let mut total = 0.0;
    for (_, alt) in points {
        if alt >= reference + MIN_CLIMB_M {
            total += alt - reference;
            reference = alt;
        } else if alt <= reference - MIN_CLIMB_M {
            reference = alt;
        }
    }
    Some(total)
}

/// Laps from the lap messages, mapped onto the grid: a time maps to the
/// first grid sample at or after it, so pauses inside a lap are skipped.
/// The end is start + elapsed time (the timer time when elapsed is absent).
fn laps(msgs: &[&FitDataRecord], times: &[i64]) -> Vec<Lap> {
    let at = |t: i64| times.partition_point(|&x| x < t);
    let mut out: Vec<Lap> = msgs
        .iter()
        .filter_map(|m| {
            let start_t = timestamp(m, "start_time")?;
            let len = number(m, "total_elapsed_time")
                .or_else(|| number(m, "total_timer_time"))
                .filter(|v| *v >= 0.0)?;
            let (start, end) = (at(start_t), at(start_t + len.round() as i64));
            (end > start).then(|| Lap {
                start,
                end,
                step_index: number(m, "wkt_step_index").and_then(|v| u32::try_from(v as i64).ok()),
            })
        })
        .collect();
    out.sort_by_key(|l| l.start);
    out
}

/// The 1 s grid with the clock time of each sample, which [`Decoded`] leaves out.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Track {
    pub samples: Vec<Sample>,
    /// s since the Unix epoch, increasing; a jump is a pause.
    pub times: Vec<i64>,
}

/// Only the records of a FIT activity file, with their clock times.
pub fn track(bytes: &[u8]) -> Result<Track, ImportError> {
    let msgs = parse(bytes)?;
    let records: Vec<RawRecord> = msgs.iter().filter(|m| m.kind() == MesgNum::Record).filter_map(raw_record).collect();
    if records.is_empty() {
        return Err(ImportError::NoRecords);
    }
    let (samples, times) = resample_timed(&records);
    Ok(Track { samples, times })
}

/// Decode a FIT activity file.
pub fn decode(bytes: &[u8]) -> Result<Decoded, ImportError> {
    let msgs = parse(bytes)?;

    let file_type = msgs
        .iter()
        .find(|m| m.kind() == MesgNum::FileId)
        .and_then(|m| field(m, "type"))
        .and_then(text);
    if let Some(kind) = file_type.filter(|k| k != "activity") {
        return Err(ImportError::NotActivity(kind));
    }

    let of = |k: MesgNum| msgs.iter().filter(move |m| m.kind() == k);
    let sessions: Vec<&FitDataRecord> = of(MesgNum::Session).collect();
    let records: Vec<RawRecord> = of(MesgNum::Record).filter_map(raw_record).collect();
    if records.is_empty() {
        return Err(ImportError::NoRecords);
    }
    let (samples, times) = resample_timed(&records);
    let first_t = records.iter().map(|r| r.t).min().unwrap_or(0);
    let last_t = records.iter().map(|r| r.t).max().unwrap_or(0);

    let first_session = sessions.first().copied();
    let start_time_ms = first_session
        .and_then(|s| timestamp(s, "start_time"))
        .or(Some(first_t))
        .or_else(|| of(MesgNum::FileId).find_map(|m| timestamp(m, "time_created")))
        .unwrap_or(0)
        * 1000;

    let sport = first_session
        .or_else(|| of(MesgNum::Sport).next())
        .map(|m| {
            map_sport(
                field(m, "sport").and_then(text).as_deref(),
                field(m, "sub_sport").and_then(text).as_deref(),
            )
        })
        .unwrap_or(Sport::Other);

    let elapsed: Vec<f64> = sessions
        .iter()
        .filter_map(|s| number(s, "total_elapsed_time"))
        .filter(|v| *v >= 0.0)
        .collect();
    let duration_s = if elapsed.is_empty() {
        ((last_t - first_t).max(0) as usize).max(samples.len()) as u32
    } else {
        elapsed.iter().sum::<f64>().round().min(u32::MAX as f64) as u32
    };

    let distances: Vec<f64> = sessions
        .iter()
        .filter_map(|s| number(s, "total_distance"))
        .filter(|v| *v >= 0.0)
        .collect();
    let distance_m = if !distances.is_empty() {
        Some(distances.iter().sum())
    } else if let Some(d) = records.iter().filter_map(|r| r.distance_m).reduce(f64::max) {
        Some(d)
    } else if samples.iter().any(|s| s.speed_kmh.is_some()) {
        Some(samples.iter().filter_map(|s| s.speed_kmh).sum::<f64>() / 3.6)
    } else {
        None
    };

    let ascents: Vec<f64> = sessions
        .iter()
        .filter_map(|s| number(s, "total_ascent"))
        .filter(|v| *v >= 0.0)
        .collect();
    let ascent_m = if ascents.is_empty() {
        climbed(&records)
    } else {
        Some(ascents.iter().sum())
    };

    let clean = |n: String| Some(n.trim().to_string()).filter(|n| !n.is_empty());
    let workout_name = of(MesgNum::Workout)
        .find_map(|m| field(m, "wkt_name").and_then(text))
        .and_then(clean);
    let name = workout_name
        .clone()
        .or_else(|| {
            sessions
                .iter()
                .find_map(|s| field(s, "name").and_then(text))
        })
        .or_else(|| of(MesgNum::Sport).find_map(|m| field(m, "name").and_then(text)))
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());

    let ftp = |v: f64| (v > 0.0 && v < MAX_POWER_W).then_some(v);
    let threshold_power_w = sessions
        .iter()
        .find_map(|s| number(s, "threshold_power").and_then(ftp))
        .or_else(|| {
            of(MesgNum::ZonesTarget)
                .find_map(|m| number(m, "functional_threshold_power").and_then(ftp))
        });

    let bpm = |name: &str, metric: Metric| {
        of(MesgNum::ZonesTarget)
            .chain(of(MesgNum::TimeInZone))
            .find_map(|m| number(m, name).and_then(|v| metric.check(v).ok()))
            .map(|v| v as u16)
    };
    let rider = RiderThen {
        ftp_w: threshold_power_w,
        max_hr: bpm("max_heart_rate", Metric::MaxHr),
        lthr_bpm: bpm("threshold_heart_rate", Metric::Lthr),
        weight_kg: of(MesgNum::UserProfile).find_map(|m| number(m, "weight")).filter(|w| (30.0..=250.0).contains(w)),
    };

    Ok(Decoded {
        start_time_ms,
        sport,
        name,
        workout_name,
        duration_s,
        distance_m,
        samples,
        rider,
        ascent_m,
        laps: laps(&of(MesgNum::Lap).collect::<Vec<_>>(), &times),
    })
}

/// Decode every FIT file chained in `bytes` into its messages.
fn parse(bytes: &[u8]) -> Result<Vec<FitDataRecord>, ImportError> {
    if !is_header(bytes) {
        return Err(ImportError::NotFit);
    }
    let opts: HashSet<DecodeOption> = [DecodeOption::SkipHeaderCrcValidation].into();
    let mut msgs = Vec::new();
    let mut rest = bytes;
    while is_header(rest) {
        let header = rest[0] as usize;
        let data = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let len = header + data + 2;
        // A zero data size (unfinished writer) or a truncated file: give
        // fitparser everything left and let it report.
        let (file, next) = if data == 0 || len > rest.len() {
            (rest, &rest[rest.len()..])
        } else {
            rest.split_at(len)
        };
        msgs.extend(from_bytes_with_options(file, &opts).map_err(|e| corrupt(*e))?);
        rest = next;
    }
    Ok(msgs)
}

fn is_header(b: &[u8]) -> bool {
    b.len() >= 12 && (b[0] == 12 || b[0] == 14) && &b[8..12] == b".FIT"
}

fn corrupt(e: ErrorKind) -> ImportError {
    ImportError::Corrupt(match e {
        ErrorKind::InvalidCrc(..) => "checksum mismatch".into(),
        ErrorKind::UnexpectedEof(_) => "truncated file".into(),
        other => other.to_string(),
    })
}

fn field<'a>(m: &'a FitDataRecord, name: &str) -> Option<&'a Value> {
    m.fields()
        .iter()
        .find(|f| f.name() == name)
        .map(|f| f.value())
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => a.first().and_then(text),
        _ => None,
    }
}

/// Numeric value, with raw "invalid" sentinels treated as missing.
fn to_f64(v: &Value) -> Option<f64> {
    let x = match *v {
        Value::Byte(x) | Value::Enum(x) | Value::UInt8(x) if x != u8::MAX => x as f64,
        Value::UInt8z(x) if x != 0 => x as f64,
        Value::SInt8(x) if x != i8::MAX => x as f64,
        Value::UInt16(x) if x != u16::MAX => x as f64,
        Value::UInt16z(x) if x != 0 => x as f64,
        Value::SInt16(x) if x != i16::MAX => x as f64,
        Value::UInt32(x) if x != u32::MAX => x as f64,
        Value::UInt32z(x) if x != 0 => x as f64,
        Value::SInt32(x) if x != i32::MAX => x as f64,
        Value::UInt64(x) if x != u64::MAX => x as f64,
        Value::UInt64z(x) if x != 0 => x as f64,
        Value::SInt64(x) if x != i64::MAX => x as f64,
        Value::Float32(x) => x as f64,
        Value::Float64(x) => x,
        Value::Array(ref a) => return a.first().and_then(to_f64),
        _ => return None,
    };
    x.is_finite().then_some(x)
}

fn number(m: &FitDataRecord, name: &str) -> Option<f64> {
    field(m, name).and_then(to_f64)
}

/// Seconds since the Unix epoch.
fn timestamp(m: &FitDataRecord, name: &str) -> Option<i64> {
    match field(m, name)? {
        Value::Timestamp(t) => Some(t.timestamp()),
        _ => None,
    }
}

fn raw_record(m: &FitDataRecord) -> Option<RawRecord> {
    let in_range = |v: f64, max: f64| (0.0..=max).contains(&v).then_some(v);
    let speed = number(m, "enhanced_speed")
        .or_else(|| number(m, "speed"))
        .map(|ms| ms * 3.6)
        .and_then(|v| in_range(v, MAX_SPEED_KMH));
    Some(RawRecord {
        t: timestamp(m, "timestamp")?,
        power_w: number(m, "power").and_then(|v| in_range(v, MAX_POWER_W)),
        cadence_rpm: number(m, "cadence").and_then(|v| in_range(v, MAX_CADENCE_RPM)),
        hr_bpm: number(m, "heart_rate")
            .filter(|v| *v >= 1.0 && *v < 255.0)
            .map(|v| v as u8),
        speed_kmh: speed,
        distance_m: number(m, "distance").filter(|v| *v >= 0.0),
        altitude_m: number(m, "enhanced_altitude").or_else(|| number(m, "altitude")),
    })
}

/// Map FIT sport / sub-sport names to an activity sport.
fn map_sport(sport: Option<&str>, sub: Option<&str>) -> Sport {
    let indoor = matches!(
        sub,
        Some("indoor_cycling" | "virtual_activity" | "spin" | "trainer")
    );
    match (sport, sub) {
        (_, Some("strength_training")) => Sport::Strength,
        (Some("cycling"), _) if indoor => Sport::IndoorCycling,
        (Some("fitness_equipment"), _) if indoor => Sport::IndoorCycling,
        (Some("cycling" | "e_biking"), Some("gravel_cycling" | "cyclocross" | "mixed_surface")) => {
            Sport::GravelCycling
        }
        (
            Some("cycling" | "e_biking"),
            Some("mountain" | "downhill" | "enduro" | "trail" | "e_bike_mountain"),
        ) => Sport::MountainBiking,
        (Some("cycling" | "e_biking"), _) => Sport::Cycling,
        (Some("running"), _) => Sport::Running,
        (Some("walking" | "hiking"), _) => Sport::Walking,
        (Some("swimming"), _) => Sport::Swimming,
        _ => Sport::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Activity;
    use crate::activity::tests::meta;
    use crate::fit::tests::{T0_MS, ride};
    use crate::fit::{V, Writer, crc16, encode_activity};

    fn rec(t: i64, p: f64) -> RawRecord {
        RawRecord {
            t,
            power_w: Some(p),
            hr_bpm: Some(120),
            ..Default::default()
        }
    }

    fn powers(s: &[Sample]) -> Vec<f64> {
        s.iter().map(|x| x.power_w.unwrap()).collect()
    }

    /// A FIT activity file holding only what `fill` writes.
    fn fit_file(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut w = Writer::new();
        w.msg(0, 0, &[(0, V::Enum(Some(4)))]);
        fill(&mut w);
        w.finish()
    }

    /// One 200 W record per second.
    fn power_records(w: &mut Writer, times: impl IntoIterator<Item = u32>) {
        for t in times {
            w.msg(1, 20, &[(253, V::U32(Some(t))), (7, V::U16(Some(200)))]);
        }
    }

    #[test]
    fn round_trip_own_export() {
        let (a, s) = ride(Sport::IndoorCycling);
        let d = decode(&encode_activity(&a, &s, T0_MS)).expect("decodes");
        assert_eq!(d.sport, Sport::IndoorCycling);
        assert_eq!(d.start_time_ms, T0_MS);
        assert_eq!(d.name.as_deref(), Some("Sweet spot"));
        assert_eq!(d.workout_name.as_deref(), Some("Sweet spot"), "kept apart from the name");
        assert_eq!(d.duration_s, 600);
        assert_eq!(d.samples.len(), 600);
        assert!((d.distance_m.unwrap() - 5000.0).abs() < 0.1);
        assert_eq!(d.rider, RiderThen { ftp_w: Some(250.0), ..Default::default() });
        for (i, (got, want)) in d.samples.iter().zip(&s).enumerate() {
            assert_eq!(got.t_s, i as u32);
            assert_eq!(got.power_w, want.power_w);
            assert_eq!(got.hr_bpm, want.hr_bpm);
            assert_eq!(got.cadence_rpm, want.cadence_rpm);
            assert!((got.speed_kmh.unwrap() - 30.0).abs() < 0.01);
            assert_eq!((got.target_w, got.segment), (None, None));
        }
    }

    #[test]
    fn the_riders_values_that_day() {
        // zones_target (7): max HR 1, threshold HR 2, FTP 3; user_profile (3): weight 4, max HR 11
        let of = |max: u8, lthr: u8, weight: u16| {
            let bytes = fit_file(|w| {
                w.msg(2, 3, &[(4, V::U16(Some(weight))), (11, V::U8(Some(185)))]);
                w.msg(3, 7, &[(1, V::U8(Some(max))), (2, V::U8(Some(lthr))), (3, V::U16(Some(240)))]);
                power_records(w, 0..5);
            });
            decode(&bytes).unwrap().rider
        };
        let all = RiderThen { ftp_w: Some(240.0), max_hr: Some(208), lthr_bpm: Some(187), weight_kg: Some(66.5) };
        assert_eq!(of(208, 187, 665), all);
        assert_eq!(of(0, 0, 5930), RiderThen { ftp_w: Some(240.0), ..Default::default() }, "unset or absurd");
    }

    #[test]
    fn round_trip_sports_and_missing_values() {
        for sport in [
            Sport::IndoorCycling,
            Sport::Cycling,
            Sport::GravelCycling,
            Sport::MountainBiking,
            Sport::Running,
            Sport::Walking,
            Sport::Swimming,
            Sport::Strength,
            Sport::Other,
        ] {
            let (a, s) = ride(sport);
            let d = decode(&encode_activity(&a, &s, T0_MS)).unwrap();
            assert_eq!(d.sport, sport);
        }
        let (mut a, mut s) = ride(Sport::Cycling);
        for x in &mut s[10..20] {
            *x = Sample {
                power_w: None,
                hr_bpm: None,
                cadence_rpm: None,
                speed_kmh: None,
                ..*x
            };
        }
        a.name = " ".into(); // no name: no workout message
        a.rpe = None;
        let d = decode(&encode_activity(&a, &s, T0_MS)).unwrap();
        assert_eq!(d.workout_name, None);
        assert_eq!(d.name, None);
        assert_eq!(d.samples.len(), 600);
        let x = d.samples[15];
        assert_eq!(
            (x.power_w, x.hr_bpm, x.cadence_rpm, x.speed_kmh),
            (None, None, None, None)
        );
        assert_eq!(d.samples[9].power_w, Some(250.0));
        assert_eq!(d.samples[20].power_w, Some(250.0));
    }

    #[test]
    fn chained_and_padded_files() {
        let (a, s) = ride(Sport::IndoorCycling);
        let one = encode_activity(&a, &s, T0_MS);
        let mut padded = one.clone();
        padded.extend([0u8; 7]);
        assert_eq!(decode(&padded).unwrap().samples.len(), 600);
        // two chained files: second starts 1 h later → records pause between
        let mut two = one.clone();
        two.extend(encode_activity(&a, &s, T0_MS + 3_600_000));
        let d = decode(&two).unwrap();
        assert_eq!(d.samples.len(), 1200);
        assert_eq!(d.duration_s, 1200); // sum of both sessions
        assert!((d.distance_m.unwrap() - 10_000.0).abs() < 0.2);
    }

    #[test]
    fn errors() {
        assert_eq!(decode(b""), Err(ImportError::NotFit));
        assert_eq!(
            decode(b"hello, this is not a fit file"),
            Err(ImportError::NotFit)
        );
        let (a, s) = ride(Sport::Cycling);
        let mut bad = encode_activity(&a, &s, T0_MS);
        bad[100] ^= 0xFF;
        assert!(matches!(decode(&bad), Err(ImportError::Corrupt(_))));
        let good = encode_activity(&a, &s, T0_MS);
        assert!(matches!(
            decode(&good[..good.len() / 2]),
            Err(ImportError::Corrupt(_))
        ));
        // a valid activity file without records
        let mut m = meta();
        m.duration_s = 0;
        let empty = Activity::from_samples(m, &[]).unwrap();
        let bytes = encode_activity(&empty, &[], T0_MS);
        assert_eq!(crc16(&bytes), 0);
        assert_eq!(decode(&bytes), Err(ImportError::NoRecords));
        assert!(!ImportError::NoRecords.to_string().is_empty());
    }

    #[test]
    fn short_gaps_hold_last_values() {
        let s = resample(&[
            rec(100, 200.0),
            rec(101, 210.0),
            rec(104, 300.0),
            rec(114, 50.0),
        ]);
        // 100, 101 ×3 (gap 3), 104 ×10 (gap 10 is still filled), 114
        let mut want = vec![200.0, 210.0, 210.0, 210.0];
        want.extend([300.0; 10]);
        want.push(50.0);
        assert_eq!(powers(&s), want);
        assert!(s.iter().enumerate().all(|(i, x)| x.t_s == i as u32));
        assert!(
            s.iter()
                .all(|x| x.hr_bpm == Some(120) && x.segment.is_none())
        );
    }

    #[test]
    fn long_gaps_are_pauses() {
        let s = resample(&[rec(0, 100.0), rec(1, 110.0), rec(12, 200.0), rec(13, 210.0)]);
        assert_eq!(powers(&s), vec![100.0, 110.0, 200.0, 210.0]);
        assert_eq!(s.last().unwrap().t_s, 3);
    }

    #[test]
    fn duplicates_merge_last_wins_and_unsorted_input() {
        let hr_only = RawRecord {
            t: 5,
            hr_bpm: Some(150),
            ..Default::default()
        };
        let s = resample(&[rec(6, 300.0), rec(5, 100.0), rec(5, 200.0), hr_only]);
        assert_eq!(powers(&s), vec![200.0, 300.0]);
        assert_eq!(s[0].hr_bpm, Some(150));
        assert!(resample(&[]).is_empty());
    }

    #[test]
    fn laps_skip_pauses() {
        // lap 1: 0..120; lap 2: 120..270 wall time with a 60 s pause; lap 3: 270..330
        let bytes = fit_file(|w| {
            power_records(w, (1_000..1_150).chain(1_210..1_330));
            for (start, elapsed, timer, step) in [
                (1_000u32, 120u32, 120u32, 0u16),
                (1_120, 150, 90, 1),
                (1_270, 60, 60, 2),
            ] {
                w.msg(
                    3,
                    19,
                    &[
                        (253, V::U32(Some(start + elapsed))),
                        (2, V::U32(Some(start))),
                        (7, V::U32(Some(elapsed * 1000))),
                        (8, V::U32(Some(timer * 1000))),
                        (71, V::U16(Some(step))),
                    ],
                );
            }
        });
        let d = decode(&bytes).unwrap();
        assert_eq!(d.samples.len(), 270);
        let spans: Vec<_> = d.laps.iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(spans, [(0, 120), (120, 210), (210, 270)]);
        assert_eq!(d.laps[1].step_index, Some(1));
    }

    #[test]
    fn laps_without_step_index_are_none() {
        // (a) a lap message without field 71
        let bytes = fit_file(|w| {
            power_records(w, 1_000..1_060);
            w.msg(
                3,
                19,
                &[
                    (253, V::U32(Some(1_060))),
                    (2, V::U32(Some(1_000))),
                    (7, V::U32(Some(60_000))),
                ],
            );
        });
        let d = decode(&bytes).unwrap();
        assert_eq!(d.laps.len(), 1);
        assert_eq!(d.laps[0].step_index, None);

        // (b) our own export of samples without a segment (writes 0xFFFF)
        let (a, mut s) = ride(Sport::IndoorCycling);
        s.iter_mut().for_each(|x| x.segment = None);
        let d = decode(&encode_activity(&a, &s, T0_MS)).unwrap();
        assert!(!d.laps.is_empty());
        assert!(d.laps.iter().all(|l| l.step_index.is_none()));
    }

    /// Ascent read from one record per altitude (m), and sessions with a total ascent.
    fn ascent(altitudes: &[f64], sessions: &[u16], enhanced: bool) -> Option<f64> {
        let bytes = fit_file(|w| {
            for (i, a) in altitudes.iter().enumerate() {
                let raw = ((a + 500.0) * 5.0).round();
                let alt = if enhanced {
                    (78, V::U32(Some(raw as u32)))
                } else {
                    (2, V::U16(Some(raw as u16)))
                };
                w.msg(1, 20, &[(253, V::U32(Some(1_000 + i as u32))), alt]);
            }
            if altitudes.is_empty() {
                w.msg(2, 20, &[(253, V::U32(Some(1_000)))]);
            }
            for a in sessions {
                w.msg(3, 18, &[(22, V::U16(Some(*a)))]);
            }
        });
        decode(&bytes).unwrap().ascent_m
    }

    #[test]
    fn session_ascent_wins_over_the_altitude_trace() {
        assert_eq!(ascent(&[100.0, 900.0], &[120, 30], false), Some(150.0));
    }

    #[test]
    fn ascent_from_altitude_with_hysteresis() {
        let trace = [100.0, 101.0, 100.0, 105.0, 104.0, 110.0];
        for enhanced in [false, true] {
            assert_eq!(ascent(&trace, &[], enhanced), Some(10.0), "enhanced {enhanced}");
        }
        // A real descent lowers the reference: 10 up, 20 down, 20 up.
        assert_eq!(ascent(&[100.0, 110.0, 90.0, 110.0], &[], false), Some(30.0));
        assert_eq!(ascent(&[100.0, 90.0], &[], false), Some(0.0));
    }

    #[test]
    fn no_altitude_no_ascent() {
        assert_eq!(ascent(&[], &[], false), None);
        let (a, s) = ride(Sport::IndoorCycling);
        let d = decode(&encode_activity(&a, &s, T0_MS)).unwrap();
        assert_eq!(d.ascent_m, None);
    }

    #[test]
    fn sport_mapping() {
        for (sport, sub, expected) in [
            ("cycling", "indoor_cycling", Sport::IndoorCycling),
            ("cycling", "virtual_activity", Sport::IndoorCycling),
            ("cycling", "spin", Sport::IndoorCycling),
            ("fitness_equipment", "indoor_cycling", Sport::IndoorCycling),
            ("cycling", "road", Sport::Cycling),
            ("cycling", "gravel_cycling", Sport::GravelCycling),
            ("cycling", "cyclocross", Sport::GravelCycling),
            ("cycling", "mountain", Sport::MountainBiking),
            ("cycling", "downhill", Sport::MountainBiking),
            ("cycling", "enduro", Sport::MountainBiking),
            ("e_biking", "e_bike_mountain", Sport::MountainBiking),
            ("running", "trail", Sport::Running),
            ("hiking", "generic", Sport::Walking),
            ("walking", "generic", Sport::Walking),
            ("swimming", "lap_swimming", Sport::Swimming),
            ("training", "strength_training", Sport::Strength),
            ("fitness_equipment", "strength_training", Sport::Strength),
            ("training", "yoga", Sport::Other),
        ] {
            assert_eq!(map_sport(Some(sport), Some(sub)), expected, "{sport}/{sub}");
        }
        assert_eq!(map_sport(Some("cycling"), None), Sport::Cycling);
        assert_eq!(map_sport(None, None), Sport::Other);
    }

    #[test]
    fn sentinels_dropped() {
        assert_eq!(to_f64(&Value::UInt16(u16::MAX)), None);
        assert_eq!(to_f64(&Value::UInt8(u8::MAX)), None);
        assert_eq!(to_f64(&Value::UInt8(0)), Some(0.0));
        assert_eq!(to_f64(&Value::Float64(f64::NAN)), None);
        assert_eq!(to_f64(&Value::Array(vec![Value::UInt16(7)])), Some(7.0));
        assert_eq!(to_f64(&Value::String("x".into())), None);
    }
}
