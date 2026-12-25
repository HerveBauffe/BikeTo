//! The hard efforts of a ride. Three ways to find them, the surest first: the steps of the
//! planned workout it was lined up with (D-55), the laps of a structured workout, then the
//! power itself. An outdoor ride breaks into dozens of short surges, so without a regular
//! pattern only efforts of a few minutes count, and often nothing does.

use serde::{Deserialize, Serialize};

use super::aerobic::median;
use super::workout_fit::{Lap, WorkoutFit};
use crate::workout::{Segment, SegmentKind};
use crate::zones::zone_index;

/// A planned step from this share of FTP is part of an effort: tempo and up.
const PLAN_HARD: f64 = 0.76;
/// In the power, an effort starts over the first share of FTP and lasts while over the second.
const START: f64 = 0.88;
const STAY: f64 = 0.78;
/// Gaps shorter than this don't split an effort (s).
const JOIN_S: usize = 12;
/// The shortest effort looked at (s).
const MIN_S: usize = 20;
/// One under a minute is a surge unless it is over this share of FTP.
const SHORT_S: usize = 60;
const SHORT_HARD: f64 = 1.05;
/// Without a pattern, efforts of this length at least (s).
const LONG_S: usize = 180;
/// Same length: within this share.
pub const SAME_LENGTH: f64 = 0.20;
/// A pattern: this many efforts of one length, and this share of all those found.
const REGULAR_MIN: usize = 3;
const REGULAR_SHARE: f64 = 0.6;
/// A lap is an effort when the laps around it are this much easier.
const LAP_EASIER: f64 = 0.8;
/// The heart rate peaks a little after the effort (s).
const HR_LAG_S: usize = 15;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EffortSource {
    Plan,
    Laps,
    Power,
}

/// One effort: sample range, end exclusive (empty when a planned one wasn't ridden).
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effort {
    pub start: usize,
    pub end: usize,
    /// Seconds ridden, and planned.
    pub ridden_s: u32,
    pub planned_s: Option<u32>,
    pub avg_w: Option<f64>,
    pub target_w: Option<f64>,
    pub max_hr: Option<f64>,
}

#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Efforts {
    pub source: EffortSource,
    pub list: Vec<Effort>,
    /// Indices into `list` of the main set: the efforts of one length with the most time.
    pub main: Vec<usize>,
}

/// A main set in short, stored per ride to find the ones alike.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reps {
    pub count: u32,
    pub length_s: u32,
    pub watts: f64,
    /// Zone index, 0 = Z1.
    pub zone: usize,
    /// Mean of the efforts' highest heart rates.
    pub max_hr: Option<f64>,
}

impl Efforts {
    fn new(source: EffortSource, list: Vec<Effort>) -> Option<Efforts> {
        let lengths: Vec<u32> = list.iter().map(|e| e.planned_s.unwrap_or(e.ridden_s)).collect();
        let main = main_set(&lengths);
        (!list.is_empty()).then_some(Efforts { source, list, main })
    }

    /// A set of repeated efforts, not a few long ones found on the road.
    pub fn is_set(&self) -> bool {
        self.source != EffortSource::Power || self.main.len() >= REGULAR_MIN
    }

    /// The main set in short; `None` when fewer than two of its efforts were ridden.
    pub fn reps(&self, ftp_w: f64) -> Option<Reps> {
        let main: Vec<(&Effort, f64)> =
            self.main.iter().map(|&i| &self.list[i]).filter_map(|e| Some((e, e.avg_w?))).collect();
        if main.len() < 2 || ftp_w <= 0.0 {
            return None;
        }
        let time: f64 = main.iter().map(|(e, _)| f64::from(e.ridden_s)).sum();
        let watts = main.iter().map(|(e, w)| w * f64::from(e.ridden_s)).sum::<f64>() / time;
        let mut lengths: Vec<f64> = main.iter().map(|(e, _)| f64::from(e.ridden_s)).collect();
        let hr: Vec<f64> = main.iter().filter_map(|(e, _)| e.max_hr).collect();
        Some(Reps {
            count: main.len() as u32,
            length_s: median(&mut lengths).round() as u32,
            watts,
            zone: zone_index(watts / ftp_w),
            max_hr: (hr.len() * 2 > main.len()).then(|| hr.iter().sum::<f64>() / hr.len() as f64),
        })
    }
}

/// Whether two lengths are the same, within [`SAME_LENGTH`] of the longer.
pub fn same_length(a: u32, b: u32) -> bool {
    f64::from(a.abs_diff(b)) <= SAME_LENGTH * f64::from(a.max(b))
}

/// The efforts alike in length with the most time in all.
fn main_set(lengths: &[u32]) -> Vec<usize> {
    let like = |l: u32| -> Vec<usize> { (0..lengths.len()).filter(|&i| same_length(lengths[i], l)).collect() };
    let time = |set: &[usize]| set.iter().map(|&i| lengths[i]).sum::<u32>();
    let mut best: Vec<usize> = Vec::new();
    for &l in lengths {
        let set = like(l);
        if time(&set) > time(&best) {
            best = set;
        }
    }
    best
}

fn effort(start: usize, end: usize, power: &[f64], hr: &[Option<f64>]) -> Effort {
    let peak = hr[start.min(hr.len())..(end + HR_LAG_S).min(hr.len())].iter().flatten().copied().fold(0.0, f64::max);
    Effort {
        start,
        end,
        ridden_s: (end - start) as u32,
        planned_s: None,
        avg_w: power.get(start..end).filter(|p| !p.is_empty()).map(mean),
        target_w: None,
        max_hr: (end > start && peak > 0.0).then_some(peak),
    }
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

/// The efforts of the planned workout as they were ridden: its hard steps, those that follow
/// each other without a rest joined (over-unders). `None` without power. Seconds without power
/// don't count in the watts, as in the step table (D-55).
pub fn from_plan(segments: &[Segment], fit: &WorkoutFit, power: &[Option<f64>], hr: &[Option<f64>]) -> Option<Efforts> {
    if !power.iter().flatten().any(|p| *p > 0.0) {
        return None;
    }
    let hard = |s: &Segment| {
        matches!(s.kind, SegmentKind::Steady | SegmentKind::IntervalOn | SegmentKind::IntervalOff)
            && s.power_start.is_some_and(|p| (p + s.power_end.unwrap_or(p)) / 2.0 >= PLAN_HARD)
    };
    let mut list = Vec::new();
    let mut i = 0;
    while i < segments.len() {
        let n = segments[i..].iter().take_while(|s| hard(s)).count();
        if n == 0 {
            i += 1;
            continue;
        }
        let steps: Vec<_> = fit.steps.iter().filter(|s| (i..i + n).contains(&s.segment)).collect();
        i += n;
        let planned_s: u32 = steps.iter().map(|s| s.planned_s).sum();
        let pieces: Vec<(usize, usize)> = steps.iter().flat_map(|s| s.pieces.iter().copied()).collect();
        let start = pieces.iter().map(|p| p.0).min().unwrap_or(0);
        let end = pieces.iter().map(|p| p.1).max().unwrap_or(start).min(power.len());
        let start = start.min(end);
        let ridden_s: u32 = steps.iter().map(|s| s.actual_s).sum();
        let watts: Vec<f64> = pieces.iter().flat_map(|&(a, b)| &power[a.min(end)..b.min(end)]).flatten().copied().collect();
        let target: Option<f64> = steps
            .iter()
            .map(|s| Some((s.target_start_w? + s.target_end_w?) / 2.0 * f64::from(s.planned_s)))
            .sum();
        list.push(Effort {
            ridden_s,
            planned_s: Some(planned_s),
            avg_w: (ridden_s > 0 && !watts.is_empty()).then(|| mean(&watts)),
            target_w: target.filter(|_| planned_s > 0).map(|t| t / f64::from(planned_s)),
            ..effort(start, end, &[], hr)
        });
    }
    Efforts::new(EffortSource::Plan, list)
}

/// The efforts of a ride without a plan: its laps when they alternate hard and easy, else
/// its power. Outdoors the road makes patterns of its own, so there the power only gives the
/// long efforts. `None` when nothing stands out.
pub fn find(power: &[f64], hr: &[Option<f64>], laps: &[Lap], ftp_w: f64, outdoors: bool) -> Option<Efforts> {
    if ftp_w <= 0.0 || power.is_empty() {
        return None;
    }
    let build = |source, ranges: Vec<(usize, usize)>| {
        Efforts::new(source, ranges.into_iter().map(|(a, b)| effort(a, b, power, hr)).collect())
    };
    let by_laps = hard_laps(power, laps, ftp_w);
    if is_regular(&by_laps) {
        return build(EffortSource::Laps, by_laps);
    }
    let found = surges(power, ftp_w);
    if !outdoors && is_regular(&found) {
        return build(EffortSource::Power, found);
    }
    build(EffortSource::Power, found.into_iter().filter(|(a, b)| b - a >= LONG_S).collect())
}

fn is_regular(ranges: &[(usize, usize)]) -> bool {
    let lengths: Vec<u32> = ranges.iter().map(|(a, b)| (b - a) as u32).collect();
    let main = main_set(&lengths).len();
    main >= REGULAR_MIN && main as f64 >= REGULAR_SHARE * ranges.len() as f64
}

/// A short effort counts only when it is hard.
fn counts(power: &[f64], (a, b): (usize, usize), ftp_w: f64) -> bool {
    b - a >= MIN_S && (b - a >= SHORT_S || mean(&power[a..b]) >= SHORT_HARD * ftp_w)
}

fn hard_laps(power: &[f64], laps: &[Lap], ftp_w: f64) -> Vec<(usize, usize)> {
    let laps: Vec<(usize, usize)> =
        laps.iter().map(|l| (l.start.min(power.len()), l.end.min(power.len()))).filter(|(a, b)| b > a).collect();
    let avg: Vec<f64> = laps.iter().map(|&(a, b)| mean(&power[a..b])).collect();
    let easier = |i: Option<usize>, w: f64| i.and_then(|i| avg.get(i)).is_none_or(|x| *x <= LAP_EASIER * w);
    (0..laps.len())
        .filter(|&i| avg[i] >= START * ftp_w && counts(power, laps[i], ftp_w))
        .filter(|&i| easier(i.checked_sub(1), avg[i]) && easier(Some(i + 1), avg[i]))
        .map(|i| laps[i])
        .collect()
}

fn surges(power: &[f64], ftp_w: f64) -> Vec<(usize, usize)> {
    let n = power.len();
    let mut sum = vec![0.0; n + 1];
    for (i, p) in power.iter().enumerate() {
        sum[i + 1] = sum[i] + p;
    }
    // Centred 15 s mean.
    let smooth: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(7), (i + 8).min(n));
            (sum[b] - sum[a]) / (b - a) as f64
        })
        .collect();
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        if smooth[i] < START * ftp_w {
            i += 1;
            continue;
        }
        let mut a = i;
        while a > 0 && smooth[a - 1] >= STAY * ftp_w {
            a -= 1;
        }
        while i < n && smooth[i] >= STAY * ftp_w {
            i += 1;
        }
        match out.last_mut() {
            Some(last) if a < last.1 + JOIN_S => last.1 = i,
            _ => out.push((a, i)),
        }
    }
    // The mean blurs both ends by a few seconds: back to where the power itself went up and down.
    out.iter()
        .map(|&(mut a, mut b)| {
            let up = STAY * mean(&power[a..b]);
            while a < b && power[a] < up {
                a += 1;
            }
            while b > a && power[b - 1] < up {
                b -= 1;
            }
            let (first, last) = (a.saturating_sub(7), (b + 7).min(n));
            while a > first && power[a - 1] >= up {
                a -= 1;
            }
            while b < last && power[b] >= up {
                b += 1;
            }
            (a, b)
        })
        .filter(|&r| counts(power, r, ftp_w))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::testutil::close;
    use crate::analytics::workout_fit::fit_workout;
    use crate::workout::{Block, RampRole, Workout};

    const FTP: f64 = 250.0;

    /// Seconds at each power.
    fn ride(parts: &[(usize, f64)]) -> Vec<f64> {
        parts.iter().flat_map(|&(s, w)| std::iter::repeat_n(w, s)).collect()
    }

    fn found(power: &[f64], laps: &[Lap]) -> Option<Efforts> {
        find(power, &vec![Some(150.0); power.len()], laps, FTP, false)
    }

    fn reps_of(on: usize, w: f64, off: usize, n: usize) -> Vec<(usize, f64)> {
        std::iter::once((600, 130.0)).chain((0..n).flat_map(|_| [(on, w), (off, 120.0)])).collect()
    }

    #[test]
    fn repeated_efforts_in_the_power() {
        for (on, w, off, n) in [(180, 270.0, 180, 6), (40, 290.0, 20, 7), (30, 300.0, 30, 11), (600, 235.0, 300, 3)] {
            let e = found(&ride(&reps_of(on, w, off, n)), &[]).unwrap();
            assert_eq!(e.source, EffortSource::Power);
            let r = e.reps(FTP).unwrap();
            assert_eq!(r.count as usize, n, "{on} s");
            assert!(r.length_s.abs_diff(on as u32) <= 1, "{} for {on} s", r.length_s);
            assert!(close(r.watts, w, 6.0), "{} for {w}", r.watts);
            assert_eq!(r.max_hr, Some(150.0));
        }
    }

    #[test]
    fn a_ride_where_nothing_stands_out() {
        assert_eq!(found(&ride(&[(3600, 170.0)]), &[]), None);
        // Surges of all lengths: a group ride. Only the long ones stay.
        let mixed = ride(&[(300, 150.0), (25, 300.0), (90, 100.0), (70, 240.0), (100, 90.0), (45, 280.0), (200, 150.0), (400, 240.0), (300, 100.0)]);
        let e = found(&mixed, &[]).unwrap();
        assert_eq!(e.list.len(), 1);
        assert!(close(e.list[0].avg_w.unwrap(), 240.0, 3.0));
        assert_eq!((e.reps(FTP), e.is_set()), (None, false));
        // Outdoors, short efforts alike are the road's.
        assert_eq!(find(&ride(&reps_of(40, 290.0, 20, 7)), &[], &[], FTP, true), None);
        assert_eq!(found(&[], &[]), None);
        assert_eq!(find(&[300.0; 600], &[], &[], 0.0, false), None);
    }

    #[test]
    fn laps_first_when_they_alternate() {
        let parts = reps_of(240, 260.0, 120, 4);
        let mut at = 0;
        let laps: Vec<Lap> = parts
            .iter()
            .map(|&(s, _)| {
                at += s;
                Lap { start: at - s, end: at, step_index: None }
            })
            .collect();
        let e = found(&ride(&parts), &laps).unwrap();
        assert_eq!((e.source, e.list.len()), (EffortSource::Laps, 4));
        assert_eq!((e.list[0].start, e.list[0].end), (600, 840));
        // Laps every 5 km say nothing: the power is used.
        let auto: Vec<Lap> = (0..4).map(|i| Lap { start: i * 510, end: (i + 1) * 510, step_index: None }).collect();
        assert_eq!(found(&ride(&parts), &auto).unwrap().source, EffortSource::Power);
    }

    fn workout(blocks: Vec<Block>) -> Workout {
        Workout { blocks, ..serde_json::from_str(r#"{"name":"x","blocks":[]}"#).unwrap() }
    }

    fn planned(blocks: Vec<Block>, power: &[f64]) -> Efforts {
        let tl = workout(blocks).timeline();
        let opt: Vec<Option<f64>> = power.iter().copied().map(Some).collect();
        let laps: Vec<Lap> = tl
            .segments()
            .iter()
            .enumerate()
            .map(|(i, s)| Lap { start: (s.start_s as usize).min(power.len()), end: (s.end_s() as usize).min(power.len()), step_index: Some(i as u32) })
            .collect();
        let fit = fit_workout(tl.segments(), Some(FTP), &laps, &opt, true).unwrap();
        let power: Vec<Option<f64>> = power.iter().copied().map(Some).collect();
        from_plan(tl.segments(), &fit, &power, &vec![None; power.len()]).unwrap()
    }

    #[test]
    fn planned_efforts_openers_and_one_cut_short() {
        let blocks = || {
            vec![
                Block::ramp(RampRole::Warmup, 600, 0.5, 0.8),
                Block::intervals(3, 30, 1.1, 30, 0.5),
                Block::steady(300, 0.5),
                Block::intervals(4, 180, 1.08, 180, 0.45),
            ]
        };
        let mut p = ride(&[(600, 160.0)]);
        for _ in 0..3 { p.extend(ride(&[(30, 275.0), (30, 125.0)])); }
        p.extend(ride(&[(300, 125.0)]));
        for _ in 0..3 { p.extend(ride(&[(180, 270.0), (180, 112.0)])); }
        // Stopped before the fourth.
        let e = planned(blocks(), &p);
        assert_eq!((e.source, e.list.len()), (EffortSource::Plan, 7));
        assert_eq!(e.main, vec![3, 4, 5, 6]);
        let last = e.list[6];
        assert_eq!((last.ridden_s, last.planned_s, last.avg_w), (0, Some(180), None));
        assert!(close(e.list[3].target_w.unwrap(), 270.0, 1e-6));
        assert!(close(e.list[3].avg_w.unwrap(), 270.0, 1e-6));
        assert_eq!(e.reps(FTP).unwrap().count, 3);
        assert_eq!(e.reps(FTP).unwrap().max_hr, None);
    }

    #[test]
    fn seconds_without_power_are_not_zero_watts() {
        let blocks = || vec![Block::steady(300, 0.5), Block::intervals(3, 180, 1.08, 180, 0.45)];
        let tl = workout(blocks()).timeline();
        let laps: Vec<Lap> = tl.segments().iter().enumerate().map(|(i, s)| Lap { start: s.start_s as usize, end: s.end_s() as usize, step_index: Some(i as u32) }).collect();
        let mut p: Vec<Option<f64>> = ride(&[(300, 125.0), (180, 270.0), (180, 112.0), (180, 270.0), (180, 112.0), (180, 270.0), (180, 112.0)]).into_iter().map(Some).collect();
        p[340..360].fill(None);
        let of = |p: &[Option<f64>]| from_plan(tl.segments(), &fit_workout(tl.segments(), Some(FTP), &laps, p, true).unwrap(), p, &vec![None; p.len()]);
        let e = of(&p).unwrap();
        assert!(e.list.iter().all(|x| close(x.avg_w.unwrap(), 270.0, 1e-6)), "{e:?}");
        assert_eq!(of(&vec![None; p.len()]), None);
    }

    #[test]
    fn over_unders_are_one_effort() {
        let p = ride(&[(300, 125.0), (120, 262.0), (120, 225.0), (120, 262.0), (300, 125.0)]);
        let e = planned(vec![Block::steady(300, 0.5), Block::steady(120, 1.05), Block::steady(120, 0.9), Block::steady(120, 1.05), Block::steady(300, 0.5)], &p);
        assert_eq!(e.list.len(), 1);
        assert_eq!(e.list[0].planned_s, Some(360));
    }

    #[test]
    fn an_easy_plan_has_none() {
        let tl = workout(vec![Block::steady(3600, 0.7)]).timeline();
        let p = vec![Some(175.0); 3600];
        let fit = fit_workout(tl.segments(), Some(FTP), &[Lap { start: 0, end: 3600, step_index: Some(0) }], &p, true).unwrap();
        assert_eq!(from_plan(tl.segments(), &fit, &vec![Some(175.0); 3600], &[]), None);
    }
}
