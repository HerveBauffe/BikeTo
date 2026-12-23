//! Local calendar days (D-33).
//!
//! A [`Day`] is a number of days since 1970-01-01, serialised as `"YYYY-MM-DD"`.
//! The day of an instant uses a fixed UTC offset passed by the frontend:
//!
//! **`tz_offset_min` is minutes EAST of UTC** (Paris in winter: `+60`, New York in
//! winter: `-300`). In the browser this is `-new Date().getTimezoneOffset()` (note
//! the minus: `getTimezoneOffset` counts minutes WEST of UTC).
//!
//! `day = floor((ms + tz_offset_min × 60 000) / 86 400 000)`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const MS_PER_DAY: i64 = 86_400_000;

/// A local calendar day: days since 1970-01-01. JSON: `"YYYY-MM-DD"`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Day(pub i32);

impl Day {
    /// The local day of an instant (ms since the Unix epoch), `tz_offset_min`
    /// minutes east of UTC.
    pub fn of_ms(ms: i64, tz_offset_min: i32) -> Day {
        Day((ms + i64::from(tz_offset_min) * 60_000).div_euclid(MS_PER_DAY) as i32)
    }

    /// Local midnight starting this day, as ms since the Unix epoch.
    pub fn start_ms(self, tz_offset_min: i32) -> i64 {
        i64::from(self.0) * MS_PER_DAY - i64::from(tz_offset_min) * 60_000
    }

    /// `None` for an invalid date.
    pub fn from_ymd(y: i32, m: u32, d: u32) -> Option<Day> {
        if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        Some(Day(days_from_civil(y, m, d)))
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        civil_from_days(self.0)
    }

    pub fn year(self) -> i32 {
        self.ymd().0
    }

    /// `self + n` days.
    pub fn shift(self, n: i32) -> Day {
        Day(self.0 + n)
    }

    /// Days from `other` to `self`.
    pub fn since(self, other: Day) -> i32 {
        self.0 - other.0
    }

    /// ISO weekday, 0 = Monday … 6 = Sunday (1970-01-01 was a Thursday).
    pub fn weekday(self) -> u32 {
        (self.0 + 3).rem_euclid(7) as u32
    }

    /// The Monday starting this day's ISO week.
    pub fn week_start(self) -> Day {
        self.shift(-(self.weekday() as i32))
    }

    /// Parse `"YYYY-MM-DD"`.
    pub fn parse(s: &str) -> Option<Day> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<u32> {
            let part = s.get(r)?;
            part.bytes()
                .all(|c| c.is_ascii_digit())
                .then(|| part.parse().ok())?
        };
        Day::from_ymd(num(0..4)? as i32, num(5..7)?, num(8..10)?)
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

impl std::str::FromStr for Day {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Day::parse(s).ok_or_else(|| format!("invalid date {s:?}, expected YYYY-MM-DD"))
    }
}

impl Serialize for Day {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Day {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = std::borrow::Cow::<str>::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Howard Hinnant's `days_from_civil` (public domain algorithm).
fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as i32;
    era * 146_097 + doe - 719_468
}

/// Howard Hinnant's `civil_from_days` (same as in `src-tauri/src/activities.rs`).
fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i32::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        assert_eq!(Day(0).ymd(), (1970, 1, 1));
        assert_eq!(Day(-1).ymd(), (1969, 12, 31));
        assert_eq!(Day(20_513).ymd(), (2026, 3, 1));
        assert_eq!(Day(11_016).ymd(), (2000, 2, 29));
        for z in -800_000..800_000 {
            if z % 997 != 0 {
                continue;
            }
            let (y, m, d) = Day(z).ymd();
            assert_eq!(Day::from_ymd(y, m, d), Some(Day(z)));
        }
        assert_eq!(Day::from_ymd(2026, 2, 29), None);
        assert_eq!(
            Day::from_ymd(2024, 2, 29).map(|d| d.ymd()),
            Some((2024, 2, 29))
        );
        assert_eq!(Day::from_ymd(2026, 13, 1), None);
        assert_eq!(Day::from_ymd(2026, 4, 31), None);
    }

    #[test]
    fn serde_and_parse() {
        let d = Day::from_ymd(2026, 11, 21).unwrap();
        assert_eq!(serde_json::to_string(&d).unwrap(), "\"2026-11-21\"");
        assert_eq!(serde_json::from_str::<Day>("\"2026-11-21\"").unwrap(), d);
        assert!(serde_json::from_str::<Day>("\"2026-11-31\"").is_err());
        assert!(serde_json::from_str::<Day>("20_513").is_err());
        assert_eq!(Day::parse("0999-01-05").unwrap().to_string(), "0999-01-05");
        for bad in [
            "2026-1-01",
            "2026/11/21",
            "",
            "2026-11-2x",
            "+026-11-21",
            "2026-11-21 ",
        ] {
            assert_eq!(Day::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn local_day_of_instant() {
        // 2026-11-21 23:30 UTC
        let ms = Day::from_ymd(2026, 11, 21).unwrap().start_ms(0) + 23 * 3_600_000 + 1_800_000;
        assert_eq!(Day::of_ms(ms, 0).to_string(), "2026-11-21");
        // Paris (+60): already 00:30 on the 22nd.
        assert_eq!(Day::of_ms(ms, 60).to_string(), "2026-11-22");
        // New York (−300): 18:30 on the 21st.
        assert_eq!(Day::of_ms(ms, -300).to_string(), "2026-11-21");
        // 02:00 UTC is still the previous day in New York.
        let early = Day::from_ymd(2026, 11, 21).unwrap().start_ms(0) + 2 * 3_600_000;
        assert_eq!(Day::of_ms(early, -300).to_string(), "2026-11-20");
        // Before 1970.
        assert_eq!(Day::of_ms(-1, 0), Day(-1));
        // start_ms is the inverse at local midnight.
        let d = Day::from_ymd(2026, 6, 1).unwrap();
        assert_eq!(Day::of_ms(d.start_ms(120), 120), d);
        assert_eq!(Day::of_ms(d.start_ms(120) - 1, 120), d.shift(-1));
    }

    #[test]
    fn weekdays() {
        assert_eq!(Day(0).weekday(), 3); // Thursday
        let sat = Day::from_ymd(2026, 11, 21).unwrap();
        assert_eq!(sat.weekday(), 5);
        assert_eq!(sat.week_start().to_string(), "2026-11-16");
        assert_eq!(sat.week_start().week_start(), sat.week_start());
        assert_eq!(Day(-4).weekday(), 6); // 1969-12-28, Sunday
    }
}
