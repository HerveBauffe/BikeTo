//! Heart Rate service (0x180D).

use crate::{u16le, uuid16};
use uuid::Uuid;

pub const SERVICE: Uuid = uuid16(0x180d);
pub const MEASUREMENT: Uuid = uuid16(0x2a37);

/// Heart Rate Measurement (0x2A37) in bpm. `None` for a malformed value or 0 bpm (no skin
/// contact), so the UI lets the last value go stale instead of recording zeros.
pub fn parse(v: &[u8]) -> Option<u16> {
    parse_measurement(v).map(|m| m.bpm)
}

/// A Heart Rate Measurement with its RR intervals.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Measurement {
    pub bpm: u16,
    /// RR intervals in milliseconds, oldest first (may be empty).
    pub rr_ms: Vec<f64>,
}

/// Heart Rate Measurement (0x2A37): flags, then the rate (uint8, or uint16 with bit 0), the
/// energy expended (uint16, with bit 3) and RR intervals (uint16 in 1/1024 s, with bit 4) to
/// the end. `None` for a malformed value or 0 bpm (see [`parse`]).
pub fn parse_measurement(v: &[u8]) -> Option<Measurement> {
    let flags = *v.first()?;
    let (bpm, mut o) = if flags & 0x01 != 0 { (u16le(v, 1)?, 3) } else { (u16::from(*v.get(1)?), 2) };
    if bpm == 0 {
        return None;
    }
    if flags & 0x08 != 0 {
        o += 2; // energy expended
    }
    let mut rr_ms = Vec::new();
    if flags & 0x10 != 0 {
        while let Some(rr) = u16le(v, o) {
            rr_ms.push(f64::from(rr) * 1000.0 / 1024.0);
            o += 2;
        }
    }
    Some(Measurement { bpm, rr_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heart_rate_formats() {
        assert_eq!(parse(&[0x00, 0x8c]), Some(140), "uint8");
        assert_eq!(parse(&[0x01, 0x2c, 0x01]), Some(300), "uint16");
        assert_eq!(parse(&[0x00, 0x00]), None, "no contact");
        assert_eq!(parse(&[0x01, 0x2c]), None, "truncated");
        assert_eq!(parse(&[]), None);
    }

    #[test]
    fn rr_intervals() {
        // uint8 rate, sensor contact bits, two RR intervals: 1024/1024 s and 512/1024 s
        let m = parse_measurement(&[0x16, 60, 0x00, 0x04, 0x00, 0x02]).unwrap();
        assert_eq!(m, Measurement { bpm: 60, rr_ms: vec![1000.0, 500.0] });
        // uint16 rate, energy expended skipped, one RR interval
        let m = parse_measurement(&[0x19, 0x8c, 0x00, 0x10, 0x00, 0x00, 0x03]).unwrap();
        assert_eq!(m, Measurement { bpm: 140, rr_ms: vec![750.0] });
        // RR flag without intervals, and a trailing odd byte, are ignored
        assert_eq!(parse_measurement(&[0x10, 70]).unwrap().rr_ms, Vec::<f64>::new());
        assert_eq!(parse_measurement(&[0x10, 70, 0x00, 0x04, 0x01]).unwrap().rr_ms, vec![1000.0]);
        // no RR flag: bytes after the rate are not RR intervals
        assert_eq!(parse_measurement(&[0x00, 70, 0x00, 0x04]).unwrap().rr_ms, Vec::<f64>::new());
    }
}
