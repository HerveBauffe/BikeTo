//! FIT activity export: file_id, workout (name only), timer start/stop events,
//! 1 Hz records, one lap per workout segment, session and activity messages.
//!
//! Adapted from steffenr/zwo-trainer `src-tauri/src/fit.rs` (MIT, see NOTICE),
//! whose files import into Garmin Connect, Strava, intervals.icu and
//! TrainingPeaks.
//!
//! Timeline: samples carry workout seconds, not wall time, and each one is a
//! second of riding. Records are written one second apart from the start
//! time, so pauses are not represented: elapsed time = timer time = number
//! of samples.

use std::collections::HashMap;

use crate::activity::{Activity, Sport};
use crate::ride::Sample;

/// Seconds between the Unix epoch and the FIT epoch (1989-12-31T00:00:00Z).
pub const FIT_EPOCH_S: i64 = 631_065_600;

/// Longest workout name written (bytes, without the terminating NUL).
const MAX_NAME: usize = 63;

#[derive(Clone)]
pub(crate) enum V {
    Enum(Option<u8>),
    U8(Option<u8>),
    U16(Option<u16>),
    U32(Option<u32>),
    U32z(Option<u32>),
    /// NUL-terminated UTF-8 string (the bytes include the terminator).
    Str(Vec<u8>),
}

impl V {
    fn base(&self) -> (u8, u8) {
        match self {
            V::Enum(_) => (1, 0x00),
            V::U8(_) => (1, 0x02),
            V::U16(_) => (2, 0x84),
            V::U32(_) => (4, 0x86),
            V::U32z(_) => (4, 0x8C),
            V::Str(b) => (b.len() as u8, 0x07),
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            V::Enum(v) | V::U8(v) => out.push(v.unwrap_or(0xFF)),
            V::U16(v) => out.extend(v.unwrap_or(0xFFFF).to_le_bytes()),
            V::U32(v) => out.extend(v.unwrap_or(0xFFFF_FFFF).to_le_bytes()),
            V::U32z(v) => out.extend(v.unwrap_or(0).to_le_bytes()),
            V::Str(b) => out.extend(b),
        }
    }

    /// A FIT string: trimmed, cut to `max` bytes on a character boundary, NUL-terminated.
    fn text(s: &str, max: usize) -> V {
        let s = s.trim();
        let mut end = s.len().min(max);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let mut b = s.as_bytes()[..end].to_vec();
        b.push(0);
        V::Str(b)
    }
}

type Signature = Vec<(u16, u8, u8)>;

pub(crate) struct Writer {
    data: Vec<u8>,
    defs: HashMap<u8, Signature>,
}

impl Writer {
    pub(crate) fn new() -> Self {
        Self {
            data: vec![],
            defs: HashMap::new(),
        }
    }

    /// Write one message; emits a definition record first if the local type's layout changed.
    pub(crate) fn msg(&mut self, local: u8, global: u16, fields: &[(u8, V)]) {
        let sig: Signature = std::iter::once((global, 0, 0))
            .chain(fields.iter().map(|(n, v)| {
                let (size, base) = v.base();
                (*n as u16, size, base)
            }))
            .collect();
        if self.defs.get(&local) != Some(&sig) {
            self.data.push(0x40 | local);
            self.data.push(0); // reserved
            self.data.push(0); // little endian
            self.data.extend(global.to_le_bytes());
            self.data.push(fields.len() as u8);
            for (n, v) in fields {
                let (size, base) = v.base();
                self.data.extend([*n, size, base]);
            }
            self.defs.insert(local, sig);
        }
        self.data.push(local);
        for (_, v) in fields {
            v.write(&mut self.data);
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        let mut hdr = vec![14u8, 0x20];
        hdr.extend(2132u16.to_le_bytes()); // profile 21.32
        hdr.extend((self.data.len() as u32).to_le_bytes());
        hdr.extend(b".FIT");
        let hcrc = crc16(&hdr);
        hdr.extend(hcrc.to_le_bytes());
        let mut out = hdr;
        out.extend(self.data);
        let crc = crc16(&out);
        out.extend(crc.to_le_bytes());
        out
    }
}

/// FIT CRC-16. The CRC of a whole file (trailing CRC included) is 0.
pub fn crc16(bytes: &[u8]) -> u16 {
    const T: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800,
        0xB401, 0x5000, 0x9C01, 0x8801, 0x4400,
    ];
    let mut crc: u16 = 0;
    for &b in bytes {
        let mut tmp = T[(crc & 0xF) as usize];
        crc = (crc >> 4) & 0x0FFF;
        crc ^= tmp ^ T[(b & 0xF) as usize];
        tmp = T[(crc & 0xF) as usize];
        crc = (crc >> 4) & 0x0FFF;
        crc ^= tmp ^ T[((b >> 4) & 0xF) as usize];
    }
    crc
}

/// Per-lap aggregates.
#[derive(Default, Clone, Copy)]
struct Agg {
    n: u32,
    p_sum: f64,
    p_n: u32,
    p_max: f64,
    hr_sum: f64,
    hr_n: u32,
    hr_max: f64,
    c_sum: f64,
    c_n: u32,
    c_max: f64,
    v_max: f64,
    dist: f64,
}

impl Agg {
    fn add(&mut self, s: &Sample, dist_inc: f64) {
        self.n += 1;
        self.dist += dist_inc;
        if let Some(p) = power(s) {
            self.p_sum += p;
            self.p_n += 1;
            self.p_max = self.p_max.max(p);
        }
        self.add_hr(s.hr_bpm.filter(|h| *h > 0));
        if let Some(c) = cadence(s) {
            self.c_sum += c;
            self.c_n += 1;
            self.c_max = self.c_max.max(c);
        }
        if let Some(v) = speed_ms(s) {
            self.v_max = self.v_max.max(v);
        }
    }

    fn add_hr(&mut self, hr: Option<u8>) {
        if let Some(h) = hr {
            self.hr_sum += h as f64;
            self.hr_n += 1;
            self.hr_max = self.hr_max.max(h as f64);
        }
    }

    fn avg(sum: f64, n: u32) -> Option<f64> {
        (n > 0).then(|| sum / n as f64)
    }
}

fn power(s: &Sample) -> Option<f64> {
    s.power_w.filter(|p| p.is_finite()).map(|p| p.max(0.0))
}
fn cadence(s: &Sample) -> Option<f64> {
    s.cadence_rpm.filter(|c| c.is_finite() && *c > 0.0)
}
fn speed_ms(s: &Sample) -> Option<f64> {
    s.speed_kmh
        .filter(|v| v.is_finite())
        .map(|v| v.max(0.0) / 3.6)
}

fn u8o(v: Option<f64>) -> Option<u8> {
    v.map(|x| x.round().clamp(0.0, 254.0) as u8)
}
fn u16o(v: Option<f64>) -> Option<u16> {
    v.map(|x| x.round().clamp(0.0, 65534.0) as u16)
}
/// Scaled u16 (speed in mm/s, TSS ×10, IF ×1000).
fn u16s(v: Option<f64>, scale: f64) -> Option<u16> {
    u16o(v.map(|x| x * scale))
}
fn nz(v: f64) -> Option<f64> {
    (v > 0.0).then_some(v)
}
fn ms(secs: u32) -> u32 {
    secs.saturating_mul(1000)
}

/// FIT (sport, sub_sport) for an activity sport.
fn fit_sport(sport: Sport) -> (u8, u8) {
    match sport {
        Sport::IndoorCycling => (2, 6), // cycling, indoor_cycling
        Sport::Cycling => (2, 0),
        Sport::GravelCycling => (2, 46), // gravel_cycling
        Sport::MountainBiking => (2, 8), // mountain
        Sport::Running => (1, 0),
        Sport::Walking => (11, 0),
        Sport::Swimming => (5, 0),
        Sport::Strength => (10, 20), // training, strength_training
        Sport::Other => (0, 0),
    }
}

/// Encode an activity as a FIT file (generic "development" device identity). Session
/// totals come from the activity record (so the file matches what is stored); records and
/// laps from the samples.
pub fn encode_activity(activity: &Activity, samples: &[Sample], start_time_ms: i64) -> Vec<u8> {
    let start = (start_time_ms.div_euclid(1000) - FIT_EPOCH_S).clamp(0, u32::MAX as i64) as u32;
    let n = samples.len() as u32;
    let end = start.saturating_add(n.saturating_sub(1));
    let (sport, sub_sport) = fit_sport(activity.sport);

    let mut w = Writer::new();
    let (manufacturer, product) = (255u16, 1u16); // development
    // file_id
    w.msg(
        0,
        0,
        &[
            (0, V::Enum(Some(4))), // type = activity
            (1, V::U16(Some(manufacturer))),
            (2, V::U16(Some(product))),
            (3, V::U32z(Some(3_920_261_017))), // serial number
            (4, V::U32(Some(start))),          // time_created
        ],
    );
    // workout (name only): platforms name the activity after it.
    let name = activity.name.trim();
    if !name.is_empty() {
        w.msg(
            6,
            26,
            &[
                (4, V::Enum(Some(sport))),
                (11, V::Enum(Some(sub_sport))),
                (6, V::U16(Some(0))), // num_valid_steps
                (8, V::text(name, MAX_NAME)),
            ],
        );
    }
    // timer start
    w.msg(
        2,
        21,
        &[
            (253, V::U32(Some(start))),
            (0, V::Enum(Some(0))), // event = timer
            (1, V::Enum(Some(0))), // start
        ],
    );

    let mut lap = Agg::default();
    let mut lap_start = start;
    let mut laps: Vec<(u32, u32, Agg, Option<usize>)> = vec![];
    let mut dist = 0.0f64;
    let mut prev_seg = samples.first().and_then(|s| s.segment);
    for (i, smp) in samples.iter().enumerate() {
        let t = start.saturating_add(i as u32);
        if i > 0 && smp.segment != prev_seg {
            laps.push((lap_start, t - 1, lap, prev_seg));
            lap = Agg::default();
            lap_start = t;
        }
        let inc = speed_ms(smp).unwrap_or(0.0);
        dist += inc;
        lap.add(smp, inc);
        w.msg(
            1,
            20,
            &[
                (253, V::U32(Some(t))),
                (3, V::U8(smp.hr_bpm.filter(|h| *h > 0 && *h < 255))),
                (4, V::U8(u8o(smp.cadence_rpm.filter(|c| c.is_finite())))),
                (5, V::U32(Some((dist * 100.0).round() as u32))),
                (6, V::U16(u16s(speed_ms(smp), 1000.0))),
                (7, V::U16(u16o(power(smp)))),
            ],
        );
        prev_seg = smp.segment;
    }
    laps.push((lap_start, end, lap, prev_seg));

    // timer stop
    w.msg(
        2,
        21,
        &[
            (253, V::U32(Some(end))),
            (0, V::Enum(Some(0))),
            (1, V::Enum(Some(4))), // stop_all
        ],
    );

    for (ls, le, a, seg) in &laps {
        let secs = a.n;
        w.msg(
            3,
            19,
            &[
                (253, V::U32(Some(*le))),
                (0, V::Enum(Some(9))), // event = lap
                (1, V::Enum(Some(1))), // stop
                (2, V::U32(Some(*ls))),
                (7, V::U32(Some(ms(secs)))), // total_elapsed_time
                (8, V::U32(Some(ms(secs)))), // total_timer_time
                (9, V::U32(Some((a.dist * 100.0).round() as u32))),
                (11, V::U16(Some((a.p_sum / 1000.0).round() as u16))), // calories ≈ kJ
                (13, V::U16(u16s(nz(a.dist / (secs.max(1) as f64)), 1000.0))),
                (14, V::U16(u16s(nz(a.v_max), 1000.0))),
                (15, V::U8(u8o(Agg::avg(a.hr_sum, a.hr_n)))),
                (16, V::U8(u8o(nz(a.hr_max)))),
                (17, V::U8(u8o(Agg::avg(a.c_sum, a.c_n)))),
                (18, V::U8(u8o(nz(a.c_max)))),
                (19, V::U16(u16o(Agg::avg(a.p_sum, a.p_n)))),
                (20, V::U16(u16o(nz(a.p_max)))),
                (25, V::Enum(Some(sport))),
                (39, V::Enum(Some(sub_sport))),
                // wkt_step_index: the workout step, invalid when unknown
                (71, V::U16(seg.and_then(|g| u16::try_from(g).ok()))),
            ],
        );
    }

    let secs = n;
    let dist_m = activity.distance_m.unwrap_or(dist);
    let max_speed = samples.iter().filter_map(speed_ms).fold(0.0, f64::max);
    w.msg(
        4,
        18,
        &[
            (253, V::U32(Some(end))),
            (0, V::Enum(Some(8))), // event = session
            (1, V::Enum(Some(1))), // stop
            (2, V::U32(Some(start))),
            (5, V::Enum(Some(sport))),
            (6, V::Enum(Some(sub_sport))),
            (7, V::U32(Some(ms(secs)))), // total_elapsed_time
            (8, V::U32(Some(ms(secs)))), // total_timer_time
            (9, V::U32(Some((dist_m * 100.0).round() as u32))),
            (
                11,
                V::U16(Some(activity.kj.round().clamp(0.0, 65534.0) as u16)),
            ), // calories ≈ kJ
            (14, V::U16(u16s(nz(dist_m / (secs.max(1) as f64)), 1000.0))),
            (15, V::U16(u16s(nz(max_speed), 1000.0))),
            (16, V::U8(u8o(activity.avg_hr_bpm))),
            (
                17,
                V::U8(activity.max_hr_bpm.filter(|h| *h > 0 && *h < 255)),
            ),
            (18, V::U8(u8o(activity.avg_cadence_rpm))),
            (19, V::U8(u8o(activity.max_cadence_rpm))),
            (20, V::U16(u16o(activity.avg_power_w))),
            (21, V::U16(u16o(activity.max_power_w))),
            (25, V::U16(Some(0))), // first_lap_index
            (26, V::U16(Some(laps.len() as u16))),
            (34, V::U16(u16o(activity.np_w))),
            (35, V::U16(u16s(activity.tss, 10.0))),
            (36, V::U16(u16s(activity.intensity_factor, 1000.0))),
            (45, V::U16(u16o(activity.ftp_w))), // threshold_power
            (193, V::U8(activity.rpe.map(|r| r.min(10) * 10))), // workout_rpe
        ],
    );
    w.msg(
        5,
        34,
        &[
            (253, V::U32(Some(end))),
            (0, V::U32(Some(ms(secs)))), // total_timer_time
            (1, V::U16(Some(1))),        // num_sessions
            (2, V::Enum(Some(0))),       // type = manual
            (3, V::Enum(Some(26))),      // event = activity
            (4, V::Enum(Some(1))),       // stop
        ],
    );
    w.finish()
}

/// Write the heart rate `hr` (one entry per record) into a file made by
/// [`encode_activity`]: records, and the average and maximum of the laps and the session.
/// Everything else keeps its bytes. `None` when the file is not one of ours or has another
/// number of records.
pub fn fill_heart_rate(fit: &[u8], hr: &[Option<u8>]) -> Option<Vec<u8>> {
    let mut out = fit.to_vec();
    if fit.len() < 16 || fit[0] != 14 || &fit[8..12] != b".FIT" || crc16(fit) != 0 {
        return None;
    }
    let end = 14 + u32::from_le_bytes(fit[4..8].try_into().ok()?) as usize;
    if end + 2 != fit.len() {
        return None;
    }
    /// Message number, its fields as (number, offset), size.
    type Layout = (u16, Vec<(u8, usize)>, usize);
    let mut defs: HashMap<u8, Layout> = HashMap::new();
    let mut beats = hr.iter();
    // the laps come after the records, one after the other
    let mut lapped = 0;
    let mut at = 14;
    while at < end {
        let head = fit[at];
        at += 1;
        if head & 0xF0 == 0x40 {
            let n = *fit.get(at + 4)? as usize;
            let fields = fit.get(at + 5..at + 5 + 3 * n)?;
            let mut size = 0;
            let offsets = fields
                .chunks(3)
                .map(|f| {
                    size += f[1] as usize;
                    (f[0], size - f[1] as usize)
                })
                .collect();
            defs.insert(head & 0x0F, (u16::from_le_bytes([fit[at + 2], fit[at + 3]]), offsets, size));
            at += 5 + 3 * n;
            continue;
        }
        let (kind, fields, size) = defs.get(&head).filter(|_| head < 0x10)?;
        if at + size > end {
            return None;
        }
        let mut set = |field: u8, v: Option<u8>| {
            if let Some((_, o)) = fields.iter().find(|f| f.0 == field) {
                out[at + o] = v.unwrap_or(0xFF);
            }
        };
        match kind {
            20 => {
                let h = beats.next()?.filter(|h| *h > 0 && *h < 255);
                set(3, h);
            }
            19 | 18 => {
                let (from, to, avg) = if *kind == 19 {
                    let o = at + fields.iter().find(|f| f.0 == 8)?.1; // total_timer_time (ms)
                    let from = lapped;
                    lapped += u32::from_le_bytes(fit.get(o..o + 4)?.try_into().ok()?) as usize / 1000;
                    (from, lapped, 15)
                } else {
                    (0, hr.len(), 16)
                };
                let mut a = Agg::default();
                hr.get(from..to)?.iter().for_each(|h| a.add_hr(h.filter(|h| *h > 0 && *h < 255)));
                set(avg, u8o(Agg::avg(a.hr_sum, a.hr_n)));
                set(avg + 1, u8o(nz(a.hr_max)));
            }
            _ => {}
        }
        at += size;
    }
    if beats.next().is_some() {
        return None;
    }
    let crc = crc16(&out[..end]);
    out[end..].copy_from_slice(&crc.to_le_bytes());
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::activity::tests::{meta, sample};
    use fitparser::profile::MesgNum;
    use fitparser::{FitDataRecord, Value};

    pub const T0_MS: i64 = 1_792_224_000_000;

    /// 10 min of alternating 250 W and 150 W minutes, in five 2 min segments.
    pub fn ride(sport: Sport) -> (Activity, Vec<Sample>) {
        let samples: Vec<Sample> = (0..600u32)
            .map(|i| {
                let mut s = sample(i, Some(if i % 120 < 60 { 250.0 } else { 150.0 }));
                s.hr_bpm = Some(130 + (i % 20) as u8);
                s.cadence_rpm = Some(80.0 + (i % 10) as f64);
                s.speed_kmh = Some(30.0);
                s.segment = Some((i / 120) as usize);
                s
            })
            .collect();
        let mut m = meta();
        m.ftp_w = Some(250.0);
        m.start_time_ms = T0_MS;
        m.sport = sport;
        let a = Activity::from_samples(m, &samples).unwrap();
        (a, samples)
    }

    fn field<'a>(r: &'a FitDataRecord, name: &str) -> Option<&'a Value> {
        r.fields()
            .iter()
            .find(|f| f.name() == name)
            .map(|f| f.value())
    }

    fn num(r: &FitDataRecord, name: &str) -> f64 {
        match field(r, name) {
            Some(Value::UInt8(v)) => *v as f64,
            Some(Value::UInt16(v)) => *v as f64,
            Some(Value::UInt32(v)) => *v as f64,
            Some(Value::Float64(v)) => *v,
            other => panic!("{name}: {other:?}"),
        }
    }

    fn of(records: &[FitDataRecord], kind: MesgNum) -> Vec<&FitDataRecord> {
        records.iter().filter(|r| r.kind() == kind).collect()
    }

    #[test]
    fn crc_and_header() {
        assert_eq!(crc16(&[]), 0);
        let (a, s) = ride(Sport::IndoorCycling);
        let bytes = encode_activity(&a, &s, T0_MS);
        assert_eq!(&bytes[8..12], b".FIT");
        let data_len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 14 + data_len + 2);
        assert_eq!(
            crc16(&bytes[..12]),
            u16::from_le_bytes([bytes[12], bytes[13]])
        );
        assert_eq!(crc16(&bytes), 0);
    }

    #[test]
    fn filled_heart_rate_equals_a_recorded_one() {
        let (a, s) = ride(Sport::IndoorCycling);
        let bare: Vec<Sample> = s.iter().map(|x| Sample { hr_bpm: None, ..*x }).collect();
        let without = Activity { avg_hr_bpm: None, max_hr_bpm: None, ..a.clone() };
        let hr: Vec<Option<u8>> = s.iter().map(|x| x.hr_bpm).collect();
        let fit = encode_activity(&without, &bare, T0_MS);
        assert_eq!(fill_heart_rate(&fit, &hr).unwrap(), encode_activity(&a, &s, T0_MS));
        // not ours, damaged, or another ride's heart rate
        assert_eq!(fill_heart_rate(b"nothing", &hr), None);
        assert_eq!(fill_heart_rate(&fit[..fit.len() - 1], &hr), None);
        assert_eq!(fill_heart_rate(&fit, &hr[1..]), None);
        assert_eq!(fill_heart_rate(&fit, &[&hr[..], &hr[..1]].concat()), None);
    }

    #[test]
    fn laps_carry_step_index() {
        let (a, mut s) = ride(Sport::IndoorCycling);
        for (i, smp) in s.iter_mut().enumerate() {
            smp.segment = Some(match i {
                0..200 => 0,
                200..450 => 1,
                _ => 2,
            });
        }
        let d = crate::analytics::fit_import::decode(&encode_activity(&a, &s, T0_MS)).unwrap();
        assert_eq!(d.laps.len(), 3);
        let mut next = 0;
        for (i, lap) in d.laps.iter().enumerate() {
            assert_eq!(lap.step_index, Some(i as u32));
            assert_eq!(lap.start, next);
            next = lap.end;
        }
        assert_eq!(next, 600);
    }

    #[test]
    fn decodes_with_fitparser() {
        let (a, s) = ride(Sport::IndoorCycling);
        let bytes = encode_activity(&a, &s, T0_MS);
        let recs = fitparser::from_bytes(&bytes).expect("valid FIT");

        let file_id = of(&recs, MesgNum::FileId);
        assert_eq!(file_id.len(), 1);
        assert_eq!(
            field(file_id[0], "type"),
            Some(&Value::String("activity".into()))
        );

        let workout = of(&recs, MesgNum::Workout);
        assert_eq!(
            field(workout[0], "wkt_name"),
            Some(&Value::String("Sweet spot".into()))
        );

        let events = of(&recs, MesgNum::Event);
        assert_eq!(events.len(), 2);

        let records = of(&recs, MesgNum::Record);
        assert_eq!(records.len(), 600);
        let r0 = records[0];
        assert_eq!(num(r0, "power"), 250.0);
        assert_eq!(num(r0, "cadence"), 80.0);
        assert_eq!(num(r0, "heart_rate"), 130.0);
        assert!((num(r0, "enhanced_speed") - 30.0 / 3.6).abs() < 0.01);
        assert!((num(records[599], "distance") - 5000.0).abs() < 0.1);
        assert_eq!(num(records[60], "power"), 150.0);
        match (field(r0, "timestamp"), field(records[1], "timestamp")) {
            (Some(Value::Timestamp(t0)), Some(Value::Timestamp(t1))) => {
                assert_eq!(t0.timestamp() * 1000, T0_MS);
                assert_eq!(t1.timestamp() - t0.timestamp(), 1);
            }
            other => panic!("{other:?}"),
        }

        let laps = of(&recs, MesgNum::Lap);
        assert_eq!(laps.len(), 5);
        assert_eq!(num(laps[0], "total_timer_time"), 120.0);
        assert_eq!(num(laps[0], "avg_power"), 200.0);
        assert_eq!(num(laps[0], "max_power"), 250.0);

        let session = of(&recs, MesgNum::Session);
        assert_eq!(session.len(), 1);
        let ss = session[0];
        assert_eq!(field(ss, "sport"), Some(&Value::String("cycling".into())));
        assert_eq!(
            field(ss, "sub_sport"),
            Some(&Value::String("indoor_cycling".into()))
        );
        assert_eq!(num(ss, "total_timer_time"), 600.0);
        assert_eq!(num(ss, "total_elapsed_time"), 600.0);
        assert!((num(ss, "total_distance") - 5000.0).abs() < 0.1);
        assert_eq!(num(ss, "avg_power"), 200.0);
        assert_eq!(num(ss, "max_power"), 250.0);
        assert_eq!(num(ss, "normalized_power"), a.np_w.unwrap().round());
        assert!((num(ss, "training_stress_score") - a.tss.unwrap()).abs() < 0.06);
        assert!((num(ss, "intensity_factor") - a.intensity_factor.unwrap()).abs() < 0.001);
        assert_eq!(num(ss, "threshold_power"), 250.0);
        assert_eq!(num(ss, "num_laps"), 5.0);
        assert_eq!(num(ss, "workout_rpe"), 70.0); // RPE 7, scale 10
        assert_eq!(num(ss, "total_calories"), 120.0);

        let act = of(&recs, MesgNum::Activity);
        assert_eq!(act.len(), 1);
        assert_eq!(num(act[0], "num_sessions"), 1.0);
    }

    #[test]
    fn empty_ride_still_valid() {
        let mut m = meta();
        m.duration_s = 0;
        let a = Activity::from_samples(m, &[]).unwrap();
        let bytes = encode_activity(&a, &[], T0_MS);
        assert_eq!(crc16(&bytes), 0);
        let recs = fitparser::from_bytes(&bytes).expect("valid FIT");
        assert!(of(&recs, MesgNum::Record).is_empty());
        assert_eq!(of(&recs, MesgNum::Session).len(), 1);
    }

    #[test]
    fn long_name_cut_on_char_boundary() {
        let (mut a, s) = ride(Sport::IndoorCycling);
        a.name = "ä".repeat(40); // 80 bytes → 62 bytes + NUL
        let bytes = encode_activity(&a, &s, T0_MS);
        let mut name = "ä".repeat(31).into_bytes();
        name.push(0);
        assert!(bytes.windows(name.len()).any(|w| w == name.as_slice()));
        assert!(fitparser::from_bytes(&bytes).is_ok());
    }
}
