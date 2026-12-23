//! Dated threshold history (D-50): FTP, max HR and LTHR each with a "from" day.
//!
//! A ride was ridden at the threshold the rider had that day, so analysis reads the
//! value at the activity's start day and a new value never rewrites the past. One
//! record per entry (`threshold/{id}`), so devices merge per entry (D-09, D-22).
//! Pure logic: the storage and re-analysis live in `src-tauri/src/thresholds.rs`.

use crate::activity::Activity;
use crate::analytics::{Day, HrProfile};
use crate::hr_zones::HrZones;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    Ftp,
    MaxHr,
    Lthr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThresholdSource {
    Manual,
    Garmin,
    FtpTest,
}

impl Metric {
    /// The accepted range of a value (the single table: Settings inputs, history editor,
    /// the rider validation and the Garmin step all read it).
    pub const fn range(self) -> (f64, f64) {
        match self {
            Metric::Ftp => (50.0, 600.0),
            Metric::MaxHr => (100.0, 250.0),
            Metric::Lthr => (80.0, 250.0),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Metric::Ftp => "FTP",
            Metric::MaxHr => "Max HR",
            Metric::Lthr => "LTHR",
        }
    }

    /// `value` rounded to a whole number when it is finite and inside [`Self::range`].
    pub fn check(self, value: f64) -> Result<f64, String> {
        let (lo, hi) = self.range();
        if value.is_finite() && (lo..=hi).contains(&value) {
            Ok(value.round())
        } else {
            Err(format!("{} must be between {lo} and {hi}", self.label()))
        }
    }
}

/// One dated value of a threshold.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Threshold {
    pub id: String,
    pub updated_at: i64,
    pub deleted: bool,
    pub metric: Metric,
    pub value: f64,
    /// First local day the value applies to.
    pub from: Day,
    pub source: ThresholdSource,
}

/// The latest live entry of `metric` with `from ≤ day`; before the first entry, the
/// first one (the earliest value extends backwards); `None` without entries.
pub fn value_at(entries: &[Threshold], metric: Metric, day: Day) -> Option<f64> {
    current_entry(entries, metric, day).map(|e| e.value)
}

/// The entry [`value_at`] reads on `day` (same rule: ties on `from` go to the latest
/// `updatedAt`; with all entries in the future, the earliest one).
pub fn current_entry(entries: &[Threshold], metric: Metric, day: Day) -> Option<&Threshold> {
    let live = || entries.iter().filter(|e| !e.deleted && e.metric == metric && e.value.is_finite() && e.value > 0.0);
    live()
        .filter(|e| e.from <= day)
        .max_by_key(|e| (e.from, e.updated_at))
        .or_else(|| live().min_by_key(|e| (e.from, std::cmp::Reverse(e.updated_at))))
}

/// The effective thresholds over time: the history, with the rider's current fields as
/// the fallback for a metric without any entry, plus the undated resting HR and birth year.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Thresholds {
    pub entries: Vec<Threshold>,
    pub fallback_ftp: Option<f64>,
    pub fallback_max_hr: Option<u16>,
    pub fallback_lthr: Option<u16>,
    pub resting_hr: Option<u16>,
    pub birth_year: Option<u16>,
    /// HR zone model (undated: a change re-bins every activity with HR, D-51).
    pub hr_zones: HrZones,
}

fn round_u16(v: f64) -> u16 {
    v.round().clamp(0.0, f64::from(u16::MAX)) as u16
}

impl Thresholds {
    pub fn ftp_at(&self, day: Day) -> Option<f64> {
        value_at(&self.entries, Metric::Ftp, day).or(self.fallback_ftp.filter(|f| *f > 0.0))
    }

    pub fn max_hr_at(&self, day: Day) -> Option<u16> {
        value_at(&self.entries, Metric::MaxHr, day).map(round_u16).or(self.fallback_max_hr)
    }

    pub fn lthr_at(&self, day: Day) -> Option<u16> {
        value_at(&self.entries, Metric::Lthr, day).map(round_u16).or(self.fallback_lthr)
    }

    /// HR anchors on `day` (age from the birth year at that day's year).
    pub fn hr_profile_at(&self, day: Day) -> Option<HrProfile> {
        HrProfile::resolve(self.max_hr_at(day), self.resting_hr, self.lthr_at(day), self.birth_year, day.year()).map(|p| HrProfile { zones: self.hr_zones, ..p })
    }

    /// The FTP and HR profile an activity is analysed with: FTP for cycling only.
    pub fn for_activity(&self, a: &Activity, tz_offset_min: i32) -> (Option<f64>, Option<HrProfile>) {
        let day = Day::of_ms(a.start_time, tz_offset_min);
        (if a.sport.is_cycling() { self.ftp_at(day) } else { None }, self.hr_profile_at(day))
    }

    /// `for_activity`, reduced to what the activity actually uses: FTP only with power
    /// data, the HR profile only with heart-rate data.
    fn relevant(&self, a: &Activity, tz_offset_min: i32) -> (Option<f64>, Option<HrProfile>) {
        let (ftp, hr) = self.for_activity(a, tz_offset_min);
        (ftp.filter(|_| a.avg_power_w.is_some()), hr.filter(|_| a.avg_hr_bpm.is_some()))
    }
}

/// Indexes of the live activities whose effective FTP or HR profile differs between
/// `before` and `after` (the only ones to re-analyse).
pub fn impacted(acts: &[Activity], before: &Thresholds, after: &Thresholds, tz_offset_min: i32) -> Vec<usize> {
    acts.iter()
        .enumerate()
        .filter(|(_, a)| !a.deleted && before.relevant(a, tz_offset_min) != after.relevant(a, tz_offset_min))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::testutil::{new_activity, sample};

    const DAY: i64 = 86_400_000;
    const T0: i64 = 20_000 * DAY; // a UTC midnight

    fn d(n: i32) -> Day {
        Day(20_000 + n)
    }

    fn entry(id: &str, metric: Metric, value: f64, from: Day) -> Threshold {
        Threshold { id: id.into(), updated_at: 1, deleted: false, metric, value, from, source: ThresholdSource::Manual }
    }

    fn ride(id: &str, day: i32, power: bool, hr: bool) -> Activity {
        let samples = vec![sample(power.then_some(200.0), hr.then_some(140)); 120];
        let mut a = new_activity(id, T0 + i64::from(day) * DAY + 3_600_000, 120);
        a.sport = Sport::Cycling;
        Activity::from_samples(a, &samples).unwrap()
    }

    fn th(entries: Vec<Threshold>) -> Thresholds {
        Thresholds { entries, resting_hr: Some(50), birth_year: Some(1985), ..Default::default() }
    }

    /// The `impacted` activities once `change` is made to `before`.
    fn impacted_by(acts: &[Activity], before: &Thresholds, change: impl FnOnce(&mut Thresholds)) -> Vec<usize> {
        let mut after = before.clone();
        change(&mut after);
        impacted(acts, before, &after, 0)
    }

    #[test]
    fn value_at_cases() {
        let e = vec![entry("a", Metric::Ftp, 250.0, d(0)), entry("b", Metric::Ftp, 290.0, d(10)), entry("c", Metric::MaxHr, 190.0, d(0))];
        for (metric, day, value, why) in [
            (Metric::Ftp, -5, Some(250.0), "before the first entry: the first value"),
            (Metric::Ftp, 0, Some(250.0), "on the day"),
            (Metric::Ftp, 9, Some(250.0), "between entries"),
            (Metric::Ftp, 10, Some(290.0), "on the next entry's day"),
            (Metric::Ftp, 99, Some(290.0), "after the last entry"),
            (Metric::Lthr, 0, None, "no entry of that metric"),
        ] {
            assert_eq!(value_at(&e, metric, d(day)), value, "{why}");
        }
        assert_eq!(value_at(&[], Metric::Ftp, d(0)), None);
        let mut gone = e.clone();
        gone[1].deleted = true;
        assert_eq!(value_at(&gone, Metric::Ftp, d(50)), Some(250.0), "a deleted entry is ignored");
        gone[0].deleted = true;
        assert_eq!(value_at(&gone, Metric::Ftp, d(50)), None);
    }

    #[test]
    fn current_entry_matches_value_at() {
        let mut tie = entry("old", Metric::Ftp, 250.0, d(0));
        tie.updated_at = 1;
        let mut newer = entry("new", Metric::Ftp, 260.0, d(0));
        newer.updated_at = 2;
        let e = vec![tie, newer, entry("fut", Metric::Ftp, 300.0, d(20))];
        assert_eq!(current_entry(&e, Metric::Ftp, d(5)).map(|x| x.id.as_str()), Some("new"), "same day: the latest write");
        assert_eq!(current_entry(&e, Metric::Ftp, d(20)).map(|x| x.id.as_str()), Some("fut"));
        // every entry in the future: the earliest one is what applies
        let future = vec![entry("a", Metric::MaxHr, 190.0, d(10)), entry("b", Metric::MaxHr, 200.0, d(30))];
        assert_eq!(current_entry(&future, Metric::MaxHr, d(0)).map(|x| x.id.as_str()), Some("a"));
        assert_eq!(value_at(&future, Metric::MaxHr, d(0)), Some(190.0));
        assert_eq!(current_entry(&future, Metric::Ftp, d(0)), None);
    }

    #[test]
    fn metric_ranges_are_one_table() {
        assert_eq!(Metric::Ftp.check(250.4), Ok(250.0));
        assert!(Metric::Ftp.check(49.0).is_err() && Metric::MaxHr.check(99.0).is_err() && Metric::Lthr.check(251.0).is_err());
        assert!(Metric::Lthr.check(f64::NAN).is_err());
        assert_eq!(Metric::MaxHr.check(250.0), Ok(250.0));
    }

    #[test]
    fn fallback_to_the_rider_without_entries() {
        let t = Thresholds { fallback_ftp: Some(280.0), fallback_max_hr: Some(200), ..Default::default() };
        assert_eq!(t.ftp_at(d(0)), Some(280.0));
        assert_eq!(t.max_hr_at(d(0)), Some(200));
        assert_eq!(t.lthr_at(d(0)), None);
    }

    #[test]
    fn a_new_ftp_from_today_touches_only_today() {
        let acts = [ride("old", -3, true, false), ride("today", 0, true, false), ride("later", 5, true, false)];
        let before = th(vec![entry("a", Metric::Ftp, 250.0, d(-100))]);
        let hit = impacted_by(&acts, &before, |t| t.entries.push(entry("b", Metric::Ftp, 290.0, d(0))));
        // "later" is after the new entry too, so it is impacted as well; the past is not
        assert_eq!(hit, vec![1, 2]);
    }

    #[test]
    fn a_back_dated_entry_touches_its_window_up_to_the_next_entry() {
        let acts: Vec<_> = [-5, 0, 3, 9, 10, 20].iter().map(|&n| ride(&format!("r{n}"), n, true, false)).collect();
        let before = th(vec![entry("a", Metric::Ftp, 250.0, d(-100)), entry("n", Metric::Ftp, 300.0, d(10))]);
        let hit = impacted_by(&acts, &before, |t| t.entries.push(entry("b", Metric::Ftp, 270.0, d(0))));
        assert_eq!(hit, vec![1, 2, 3], "days 0..=9 only");
    }

    #[test]
    fn resting_hr_touches_only_activities_with_hr() {
        let acts = [ride("hr", 0, true, true), ride("nohr", 0, true, false)];
        let before = th(vec![entry("m", Metric::MaxHr, 190.0, d(-100))]);
        assert_eq!(impacted_by(&acts, &before, |t| t.resting_hr = Some(45)), vec![0]);
    }

    #[test]
    fn an_hr_zone_change_touches_every_activity_with_hr() {
        let acts = [ride("hr", -5, true, true), ride("hr2", 0, false, true), ride("nohr", 0, true, false)];
        let before = th(vec![entry("m", Metric::MaxHr, 190.0, d(-100))]);
        let zones = HrZones::defaults(crate::hr_zones::HrZoneMethod::MaxHr);
        assert_eq!(impacted_by(&acts, &before, |t| t.hr_zones = zones), vec![0, 1]);
    }

    #[test]
    fn ftp_change_ignores_power_less_and_unchanged_rides() {
        let acts = [ride("nopower", 0, false, true), ride("p", 0, true, true)];
        let before = th(vec![entry("a", Metric::Ftp, 250.0, d(-100))]);
        assert_eq!(impacted_by(&acts, &before, |t| t.entries[0].value = 260.0), vec![1]);
        assert!(impacted_by(&acts, &before, |_| {}).is_empty());
    }
}
