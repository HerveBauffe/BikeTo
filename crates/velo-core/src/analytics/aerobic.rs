//! Aerobic progress: the watts ridden for a given heart rate, from the steady easy parts of
//! the rides. Drift inside one ride says little (it goes both ways from ride to ride), so
//! only the level is kept, one figure per ride, and read over weeks.

use serde::Serialize;

use super::day::Day;
use super::ride::HrProfile;
use crate::activity::Activity;
use crate::ride::Sample;

/// Left out at the start: the heart rate is still settling (s).
const SETTLE_S: usize = 600;
/// And after this, so that a long ride's fatigue doesn't count (s).
const UNTIL_S: usize = 5400;
/// Length of a steady piece (s); the heart rate is read [`LAG_S`] later than the power.
const PIECE_S: usize = 300;
const LAG_S: usize = 30;
/// A steady piece's normalized power is at most this much over its mean.
const STEADY: f64 = 1.06;
/// Its heart rate, as a share of the threshold heart rate: Z2, a little either side.
const HR_BAND: (f64, f64) = (0.72, 0.90);
/// Pieces needed for a figure.
const MIN_PIECES: usize = 4;

/// Days of rides behind a point of the trend, and the fewest rides in it.
const WINDOW_DAYS: i32 = 42;
const MIN_RIDES: usize = 3;
/// The bars shown: three months each, this one and those of the year before. Over six weeks the
/// median still moves by about 8 W on its own.
const BAR_DAYS: i32 = 91;
const BARS: i32 = 5;
const BAR_RIDES: usize = 5;

/// The level (W at [`Aerobic::bpm`]) over three months; `None` with too few rides.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AerobicBar {
    pub from: Day,
    pub to: Day,
    pub w: Option<f64>,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Aerobic {
    /// The heart rate the watts are given for.
    pub bpm: u32,
    /// Which rides: the indoor ones when there are enough. Outdoors, wind, hills and stops move
    /// the figure by tens of watts, so the two are never mixed.
    pub indoors: bool,
    /// Oldest first; the last one ends today and always has a figure.
    pub bars: Vec<AerobicBar>,
}

/// The heart rate the figures are given for: middle of Z2, to the nearest 5.
pub fn reference_bpm(hr: &HrProfile) -> u32 {
    ((0.80 * hr.lthr_bpm / 5.0).round() * 5.0) as u32
}

/// The median watts per beat of the rides in the six weeks up to `day` (included), indoors
/// or outdoors, `skip` left out.
pub fn level(acts: &[Activity], tz_offset_min: i32, day: Day, indoors: bool, skip: Option<&str>) -> Option<f64> {
    level_between(acts, tz_offset_min, (day.shift(1 - WINDOW_DAYS), day), indoors, skip)
}

/// The same over other days, both included.
pub fn level_between(acts: &[Activity], tz: i32, days: (Day, Day), indoors: bool, skip: Option<&str>) -> Option<f64> {
    let mut v = ratios(acts, tz, days, indoors, skip);
    (v.len() >= MIN_RIDES).then(|| median(&mut v))
}

fn ratios(acts: &[Activity], tz: i32, (first, last): (Day, Day), indoors: bool, skip: Option<&str>) -> Vec<f64> {
    let (from, to) = (first.start_ms(tz), last.shift(1).start_ms(tz));
    acts.iter()
        .filter(|a| !a.deleted && a.sport.is_cycling() && a.sport.is_outdoor_cycling() != indoors)
        .filter(|a| a.start_time >= from && a.start_time < to && skip != Some(a.id.as_str()))
        .filter_map(|a| a.analysis.as_ref()?.aerobic)
        .collect()
}

/// The aerobic level over the last year, by three months; `None` without a figure for the last ones.
pub fn trend(acts: &[Activity], tz_offset_min: i32, today: Day, hr: &HrProfile) -> Option<Aerobic> {
    let bpm = reference_bpm(hr);
    let bars = |indoors: bool| -> Option<Vec<AerobicBar>> {
        let bars: Vec<AerobicBar> = (0..BARS)
            .rev()
            .map(|k| {
                let to = today.shift(-BAR_DAYS * k);
                let from = to.shift(1 - BAR_DAYS);
                let mut v = ratios(acts, tz_offset_min, (from, to), indoors, None);
                AerobicBar { from, to, w: (v.len() >= BAR_RIDES).then(|| median(&mut v) * f64::from(bpm)) }
            })
            .collect();
        bars.last()?.w.is_some().then_some(bars)
    };
    [true, false].into_iter().find_map(|indoors| Some(Aerobic { bpm, indoors, bars: bars(indoors)? }))
}

/// Watts per heartbeat of a ride: the median over its steady 5 min pieces in the endurance
/// heart-rate band. `None` without enough of them.
pub fn steady_ratio(power: &[f64], samples: &[Sample], hr: &HrProfile) -> Option<f64> {
    let end = power.len().min(UNTIL_S);
    let mut ratios: Vec<f64> = (SETTLE_S..end)
        .step_by(PIECE_S)
        .filter(|i| i + PIECE_S <= end)
        .filter_map(|i| {
            let p = &power[i..i + PIECE_S];
            let mean = p.iter().sum::<f64>() / PIECE_S as f64;
            let smooth: Vec<f64> = p.windows(30).map(|w| w.iter().sum::<f64>() / 30.0).collect();
            let np = (smooth.iter().map(|x| x.powi(4)).sum::<f64>() / smooth.len() as f64).powf(0.25);
            let beats: Vec<f64> =
                samples[i + LAG_S..i + PIECE_S].iter().filter_map(|s| s.hr_bpm).filter(|h| *h > 0).map(f64::from).collect();
            if mean <= 0.0 || np / mean > STEADY || beats.len() * 10 < (PIECE_S - LAG_S) * 9 {
                return None;
            }
            let bpm = beats.iter().sum::<f64>() / beats.len() as f64;
            let share = bpm / hr.lthr_bpm;
            (share >= HR_BAND.0 && share <= HR_BAND.1).then_some(mean / bpm)
        })
        .collect();
    (ratios.len() >= MIN_PIECES).then(|| median(&mut ratios))
}

/// The median; the slice must not be empty.
pub(crate) fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Sport;
    use crate::analytics::RideAnalysis;
    use crate::analytics::testutil::{act, close, d, sample};

    fn ride(s: usize, watts: impl Fn(usize) -> f64, bpm: Option<u8>) -> Option<f64> {
        let samples: Vec<Sample> = (0..s).map(|t| sample(Some(watts(t)), bpm)).collect();
        let power: Vec<f64> = (0..s).map(watts).collect();
        let hr = HrProfile { max_bpm: 200.0, resting_bpm: 50.0, lthr_bpm: 188.0, ..Default::default() };
        steady_ratio(&power, &samples, &hr)
    }

    #[test]
    fn steady_ride() {
        assert!(close(ride(3600, |_| 180.0, Some(150)).unwrap(), 1.2, 1e-9));
        // Four pieces after the first ten minutes at least.
        assert!(ride(600 + 4 * 300, |_| 180.0, Some(150)).is_some());
        assert_eq!(ride(600 + 4 * 300 - 1, |_| 180.0, Some(150)), None);
    }

    fn rode(id: &str, day: Day, sport: Sport, ratio: f64) -> Activity {
        let mut a = act(id, day, Some(50.0), 3600);
        a.sport = sport;
        a.analysis = Some(RideAnalysis { aerobic: Some(ratio), ..Default::default() });
        a
    }

    #[test]
    fn a_year_indoors_and_outdoors() {
        let today = d("2026-12-25");
        let hr = HrProfile { max_bpm: 200.0, resting_bpm: 50.0, lthr_bpm: 188.0, ..Default::default() };
        let mut acts = Vec::new();
        for i in 0..5 {
            acts.push(rode(&format!("old{i}"), today.shift(-364 - i), Sport::IndoorCycling, 1.1));
            acts.push(rode(&format!("new{i}"), today.shift(-i * 3), Sport::IndoorCycling, 1.3));
            acts.push(rode(&format!("out{i}"), today.shift(-i), Sport::Cycling, 1.0));
        }
        let t = trend(&acts, 0, today, &hr).unwrap();
        assert_eq!((t.bpm, t.indoors, t.bars.len()), (150, true, 5));
        let w: Vec<Option<i32>> = t.bars.iter().map(|b| b.w.map(|w| w.round() as i32)).collect();
        assert_eq!(w, [Some(165), None, None, None, Some(195)]); // a hole, not a guess
        assert_eq!((t.bars[0].to, t.bars[4].from, t.bars[4].to), (today.shift(-364), today.shift(-90), today));
        // Outdoors when there is nothing indoors.
        let out: Vec<Activity> = acts.iter().filter(|a| a.sport.is_outdoor_cycling()).cloned().collect();
        assert!(!trend(&out, 0, today, &hr).unwrap().indoors);
        // This ride against the others: itself left out.
        assert!(close(level(&acts, 0, today, true, Some("new0")).unwrap(), 1.3, 1e-9));
        // A new rider.
        assert_eq!(trend(&acts[..3], 0, today, &hr), None);
        assert_eq!(trend(&[], 0, today, &hr), None);
    }

    #[test]
    fn nothing_to_say() {
        assert_eq!(ride(3600, |_| 180.0, None), None);
        assert_eq!(ride(3600, |_| 0.0, Some(150)), None); // stopped pedalling
        assert_eq!(ride(3600, |_| 300.0, Some(180)), None); // hard, not endurance
        assert_eq!(ride(3600, |t| if t / 60 % 2 == 0 { 320.0 } else { 40.0 }, Some(150)), None); // on and off
        assert_eq!(ride(0, |_| 180.0, Some(150)), None);
    }

    #[test]
    fn tiredness_of_a_long_ride_is_left_out() {
        let r = ride(4 * 3600, |t| if t < 5400 { 180.0 } else { 120.0 }, Some(150));
        assert!(close(r.unwrap(), 1.2, 1e-9));
    }
}
