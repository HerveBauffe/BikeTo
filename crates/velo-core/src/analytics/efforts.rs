//! The hard efforts of a ride. Three ways to find them, the surest first: the steps of the
//! planned workout it was lined up with (D-55), the laps of a structured workout, then the
//! power itself. Indoors an effort is what stands out from the riding around it, even below
//! threshold. An outdoor ride breaks into dozens of short surges, so there only hard minutes
//! count, and often nothing does.

use serde::Serialize;

use super::aerobic::median;
use super::workout_fit::{Lap, WorkoutFit};
use crate::workout::{Segment, SegmentKind};

/// A planned step from this share of FTP is part of an effort: tempo and up.
const PLAN_HARD: f64 = 0.76;
/// Hard riding: over the first share of FTP. On the road an effort lasts while over the second.
const START: f64 = 0.88;
const STAY: f64 = 0.78;
/// Gaps shorter than this don't split an effort (s).
const JOIN_S: usize = 20;
/// The shortest effort looked at (s).
const MIN_S: usize = 20;
/// One under a minute is a surge unless it is over this share of FTP.
const SHORT_S: usize = 50;
const SHORT_HARD: f64 = 1.05;
/// Indoors: this much of FTP above the riding before and after.
const RISE: f64 = 0.15;
/// On one side at least; on the other this is enough (a warm-up just under the effort).
const RISE_LESS: f64 = 0.08;
/// An effort starts and ends this far up from the easy riding to its top.
const EDGE: f64 = 0.35;
/// On the road, without laps to say so: an effort of 3 min is a hard one, one of 8 min may be a
/// little easier.
const ROAD_HARD: f64 = 0.92;
const ROAD_LONG_S: usize = 480;
const ROAD_LONG_HARD: f64 = 0.85;
/// A stop up to twice this (s), or of this share of the efforts around it, is in the effort.
const STOP_S: usize = 6;
const STOP_SHARE: f64 = 0.15;
/// The share of the efforts' time the short ones of a warm-up take at most.
const WARM_UP: f64 = 0.15;
/// Under this share of FTP one isn't riding.
const STOPPED: f64 = 0.35;
/// The easiest effort, and the longest one under tempo (s).
const EASY: f64 = 0.62;
const EASY_MAX_S: usize = 900;
/// A sprint: from this length (s) and share of FTP.
const SPRINT_S: usize = 8;
const SPRINT: f64 = 1.3;
/// On the road, efforts of this length at least, unless laps say so (s).
const LONG_S: usize = 180;
/// Same length: within this share.
pub const SAME_LENGTH: f64 = 0.20;
/// A pattern: this many efforts of one length, and this share of all those found.
const REGULAR_MIN: usize = 3;
const REGULAR_SHARE: f64 = 0.6;
/// "N × L" says the ride when the set is this share of its efforts.
const REPS_SHARE: f64 = 0.75;
/// A lap is an effort when the laps around it are this much easier.
const LAP_EASIER: f64 = 0.8;
/// The shortest lap that can be a part of a longer effort (s).
const LAP_JOIN_S: usize = 60;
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
    /// Indices into `list` of the efforts that matter: all but the short ones of a warm-up.
    pub main: Vec<usize>,
}

/// A main set in short.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reps {
    pub count: u32,
    pub length_s: u32,
    pub watts: f64,
}

impl Effort {
    /// As planned, else as ridden.
    fn length_s(&self) -> u32 {
        self.planned_s.unwrap_or(self.ridden_s)
    }
}

impl Efforts {
    fn new(source: EffortSource, list: Vec<Effort>) -> Option<Efforts> {
        let lengths: Vec<u32> = list.iter().map(Effort::length_s).collect();
        let main = main_efforts(&lengths);
        (!list.is_empty()).then_some(Efforts { source, list, main })
    }

    /// A set of repeated efforts, not a few long ones found on the road.
    pub fn is_set(&self) -> bool {
        self.source != EffortSource::Power || self.main.len() >= REGULAR_MIN
    }

    /// The main set in short; `None` when the efforts are of all lengths, or fewer than two of
    /// the set were ridden.
    pub fn reps(&self) -> Option<Reps> {
        let lengths: Vec<u32> = self.main.iter().map(|&i| self.list[i].length_s()).collect();
        let set = main_set(&lengths);
        let main: Vec<(&Effort, f64)> =
            set.iter().map(|&i| &self.list[self.main[i]]).filter_map(|e| Some((e, e.avg_w?))).collect();
        if main.len() < 2 || (set.len() as f64) < REPS_SHARE * lengths.len() as f64 {
            return None;
        }
        let time: f64 = main.iter().map(|(e, _)| f64::from(e.ridden_s)).sum();
        let watts = main.iter().map(|(e, w)| w * f64::from(e.ridden_s)).sum::<f64>() / time;
        let mut lengths: Vec<f64> = main.iter().map(|(e, _)| f64::from(e.ridden_s)).collect();
        Some(Reps {
            count: main.len() as u32,
            length_s: median(&mut lengths).round() as u32,
            watts,
        })
    }
}

/// Whether two lengths are the same, within [`SAME_LENGTH`] of the longer.
fn same_length(a: u32, b: u32) -> bool {
    f64::from(a.abs_diff(b)) <= SAME_LENGTH * f64::from(a.max(b))
}

/// Every effort but the short ones of a warm-up: under a minute and a half, much shorter than
/// the main ones, and little in all.
fn main_efforts(lengths: &[u32]) -> Vec<usize> {
    let set = main_set(lengths);
    let usual = set.iter().map(|&i| lengths[i]).min().unwrap_or(0);
    let small = |l: u32| l < 90 && l * 3 < usual;
    let time = |only: &dyn Fn(u32) -> bool| f64::from(lengths.iter().filter(|l| only(**l)).sum::<u32>());
    let little = time(&small) <= WARM_UP * time(&|_| true);
    (0..lengths.len()).filter(|&i| !(little && small(lengths[i]))).collect()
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
    let by_laps = hard_laps(power, laps, ftp_w, outdoors);
    let long = by_laps.len() >= 2 && by_laps.iter().all(|&(a, b)| b - a >= LONG_S && is_full(power, (a, b)));
    if is_regular(&by_laps) || outdoors && long {
        return build(EffortSource::Laps, by_laps);
    }
    if !outdoors {
        let mut found = steps(power, ftp_w);
        let over = |&(a, b): &(usize, usize), share: f64| mean(&power[a..b]) >= share * ftp_w;
        // Easy steps are efforts only in an easy set: next to hard ones they are the warm-up,
        // and one alone is just riding.
        if found.len() < 2 || found.iter().any(|r| over(r, START)) {
            found.retain(|r| over(r, PLAN_HARD));
        }
        return build(EffortSource::Power, found);
    }
    let mut found = surges(power, ftp_w);
    found.retain(|&(a, b)| {
        let hard = if b - a >= ROAD_LONG_S { ROAD_LONG_HARD } else { ROAD_HARD };
        b - a >= LONG_S && mean(&power[a..b]) >= hard * ftp_w
    });
    build(EffortSource::Power, found)
}

fn is_regular(ranges: &[(usize, usize)]) -> bool {
    let lengths: Vec<u32> = ranges.iter().map(|(a, b)| (b - a) as u32).collect();
    let main = main_set(&lengths).len();
    main >= REGULAR_MIN && main as f64 >= REGULAR_SHARE * ranges.len() as f64
}

/// The laps with easier ones around them. On the road hard laps that follow each other are one
/// effort: an over-under, or a climb with a press of the button in the middle.
fn hard_laps(power: &[f64], laps: &[Lap], ftp_w: f64, outdoors: bool) -> Vec<(usize, usize)> {
    let laps: Vec<(usize, usize)> =
        laps.iter().map(|l| (l.start.min(power.len()), l.end.min(power.len()))).filter(|(a, b)| b > a).collect();
    let watts = |&(a, b): &(usize, usize)| mean(&power[a..b]);
    let joins = |l: &&(usize, usize)| outdoors && l.1 - l.0 >= LAP_JOIN_S && watts(l) >= PLAN_HARD * ftp_w;
    let mut out = Vec::new();
    let mut i = 0;
    while i < laps.len() {
        let n = laps[i..].iter().take_while(joins).count().max(1);
        let run = (laps[i].0, laps[i + n - 1].1);
        let w = watts(&run);
        let easier = |l: Option<&(usize, usize)>| l.is_none_or(|l| watts(l) <= LAP_EASIER * w);
        let hard = match run.1 - run.0 {
            0..SPRINT_S => false,
            SPRINT_S..MIN_S => outdoors && w >= SPRINT * ftp_w,
            LONG_S.. if outdoors => w >= PLAN_HARD * ftp_w,
            _ => w >= START * ftp_w,
        };
        if hard && easier(laps[..i].last()) && easier(laps.get(i + n)) {
            out.push(run);
        }
        i += n;
    }
    out
}

/// Hard from its first minute to its last: the button was pressed where the effort is.
fn is_full(power: &[f64], (a, b): (usize, usize)) -> bool {
    let least = LAP_EASIER * mean(&power[a..b]);
    let minute = LAP_JOIN_S.min(b - a);
    mean(&power[a..a + minute]) >= least && mean(&power[b - minute..b]) >= least
}

/// The efforts seen in the power as the eye sees them: stretches that stand well above the
/// riding on both sides, whatever the FTP, so that an easier day's steps and ramps count too.
fn steps(power: &[f64], ftp_w: f64) -> Vec<(usize, usize)> {
    let rise = RISE * ftp_w;
    // A stop counts as very easy riding, else the easy riding beside it would look like an effort.
    let mut s: Vec<f64> = without_stops(&median_5(power)).into_iter().map(|p| p.max(STOPPED * ftp_w)).collect();
    let mut tops: Vec<usize> = turns(&s, rise).into_iter().filter_map(|(i, high)| high.then_some(i)).collect();
    // The legs stop for a few seconds in a long effort: one effort still.
    let mut i = 0;
    while i + 1 < tops.len() {
        let (l, r) = (stretch(&s, &tops, i), stretch(&s, &tops, i + 1));
        let gap = gap(&s, tops[i], tops[i + 1]);
        let shorter = (l.end - l.start).min(r.end - r.start) as f64;
        if ((gap.1 - gap.0) as f64) < STOP_SHARE * shorter {
            let level = s[tops[i]].min(s[tops[i + 1]]);
            s[l.end.min(gap.0)..r.start.max(gap.1)].fill(level);
            let lower = if s[tops[i]] >= s[tops[i + 1]] { i + 1 } else { i };
            tops.remove(lower);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    (0..tops.len())
        .filter_map(|i| {
            let Stretch { mut start, mut end, before, after } = stretch(&s, &tops, i);
            // An easy lead-in or way out, then a clear step: the effort is after it, or before.
            let jump = |i: usize| s[(i + 6).min(s.len() - 1)] - s[i.saturating_sub(6)] >= rise;
            let drop = |i: usize| s[i.saturating_sub(6)] - s[(i + 6).min(s.len() - 1)] >= rise;
            let easy = |a: usize, b: usize| b > a && mean(&s[a..b]) < PLAN_HARD * ftp_w;
            if let Some(j) = (start + 6..tops[i]).rev().find(|&j| jump(j) && easy(start, j - 5)) {
                start = j;
            }
            if let Some(j) = (tops[i] + 1..end.saturating_sub(6)).find(|&j| drop(j) && easy(j + 5, end)) {
                end = j;
            }
            if end <= start {
                return None;
            }
            let (len, w) = (end - start, mean(&power[start..end]));
            let over = [before, after].map(|x| x.map_or(rise, |(level, _)| w - level));
            let clear = over[0].max(over[1]) >= rise && over[0].min(over[1]) >= RISE_LESS * ftp_w;
            let both = before.is_some() && after.is_some();
            let rests = [before, after].iter().flatten().all(|&(_, s)| s >= SHORT_S / 2);
            let counts = match len {
                0..MIN_S => len >= SPRINT_S && w >= SPRINT * ftp_w,
                MIN_S..SHORT_S => w >= SHORT_HARD * ftp_w,
                _ if w >= START * ftp_w => before.is_some() || after.is_some(),
                _ if w >= PLAN_HARD * ftp_w => both,
                _ => both && rests && w >= EASY * ftp_w && len <= EASY_MAX_S,
            };
            (counts && clear).then_some((start, end))
        })
        .collect()
}

/// The part of the ride a top belongs to, with the level (W) and the length (s) of the easier
/// riding before and after it.
struct Stretch {
    start: usize,
    end: usize,
    before: Option<(f64, usize)>,
    after: Option<(f64, usize)>,
}

fn stretch(s: &[f64], tops: &[usize], i: usize) -> Stretch {
    let top = tops[i];
    let level = |(a, b): (usize, usize)| (b >= a + SPRINT_S).then(|| (median(&mut s[a..b].to_vec()), b - a));
    let left = if i == 0 { gap(s, 0, top) } else { gap(s, tops[i - 1], top) };
    let right = if i + 1 == tops.len() { gap(s, top, s.len() - 1) } else { gap(s, top, tops[i + 1]) };
    let (before, after) = (level(left), level(right));
    let edge = |b: Option<(f64, usize)>| b.map_or(0.0, |b| b.0 + EDGE * (s[top] - b.0));
    // From the easy riding inwards: a short stop inside the effort doesn't end it.
    let (a, b) = (edge(before), edge(after));
    let mut start = left.1.min(top);
    while start > left.0 && s[start - 1] >= a {
        start -= 1;
    }
    while start < top && s[start] < a {
        start += 1;
    }
    let mut end = right.0.max(top + 1);
    while end < right.1.min(s.len()) && s[end] >= b {
        end += 1;
    }
    while end > top + 1 && s[end - 1] < b {
        end -= 1;
    }
    Stretch { start, end, before, after }
}

/// Where the power turns by `rise` at least: sample and whether it is a high, in turn.
fn turns(s: &[f64], rise: f64) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    let (mut lo, mut hi) = (0, 0);
    let mut up: Option<bool> = None;
    for i in 0..s.len() {
        if s[i] > s[hi] { hi = i; }
        if s[i] < s[lo] { lo = i; }
        if up != Some(false) && s[hi] - s[i] >= rise {
            out.push((hi, true));
            (up, lo) = (Some(false), i);
        } else if up != Some(true) && s[i] - s[lo] >= rise {
            out.push((lo, false));
            (up, hi) = (Some(true), i);
        }
    }
    if up == Some(true) { out.push((hi, true)); }
    out
}

/// The easier riding between two tops, or between a top and the end of the ride: around its
/// lowest point, what stays under halfway to the lower top.
fn gap(s: &[f64], a: usize, b: usize) -> (usize, usize) {
    let low = (a..=b).min_by(|x, y| s[*x].total_cmp(&s[*y])).unwrap_or(a);
    let ends = [a, b].map(|i| s[i]);
    // an end of the ride is no top
    let top = if a == 0 || b + 1 == s.len() { ends[0].max(ends[1]) } else { ends[0].min(ends[1]) };
    let half = (s[low] + top) / 2.0;
    let from = (a..low).rev().find(|&i| s[i] > half).map_or(a, |i| i + 1);
    let to = (low..=b).find(|&i| s[i] > half).unwrap_or(b + 1);
    (from, to)
}

/// Dips of a few seconds filled up to the riding around them; everything longer keeps its edges.
fn without_stops(s: &[f64]) -> Vec<f64> {
    let around = |v: &[f64], pick: fn(f64, f64) -> f64| -> Vec<f64> {
        (0..v.len()).map(|i| v[i.saturating_sub(STOP_S)..(i + STOP_S + 1).min(v.len())].iter().copied().reduce(pick).unwrap_or(0.0)).collect()
    };
    around(&around(s, f64::max), f64::min)
}

/// Median of five seconds: no spikes, and the edges stay where they are.
fn median_5(p: &[f64]) -> Vec<f64> {
    (0..p.len()).map(|i| median(&mut p[i.saturating_sub(2)..(i + 3).min(p.len())].to_vec())).collect()
}

/// The minutes ridden hard on the road, where the power never stays level.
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
            let r = e.reps().unwrap();
            assert_eq!(r.count as usize, n, "{on} s");
            assert!(r.length_s.abs_diff(on as u32) <= 1, "{} for {on} s", r.length_s);
            assert!(close(r.watts, w, 6.0), "{} for {w}", r.watts);
            assert!(e.list.iter().all(|x| x.max_hr == Some(150.0)));
        }
    }

    #[test]
    fn a_ride_where_nothing_stands_out() {
        assert_eq!(found(&ride(&[(3600, 170.0)]), &[]), None);
        // Easy riding with stops, small steps and a slow start.
        let easy = ride(&[(300, 120.0), (900, 165.0), (25, 0.0), (900, 180.0), (5, 0.0), (600, 165.0), (90, 60.0), (900, 172.0), (300, 110.0)]);
        assert_eq!(found(&easy, &[]), None);
        // One easy step alone.
        assert_eq!(found(&ride(&[(900, 120.0), (300, 180.0), (900, 120.0)]), &[]), None);
        // Outdoors, only the hard minutes stay.
        let group = ride(&[(300, 150.0), (25, 300.0), (90, 100.0), (70, 240.0), (100, 90.0), (45, 280.0), (200, 150.0), (400, 240.0), (300, 100.0)]);
        let e = find(&group, &[], &[], FTP, true).unwrap();
        assert_eq!(e.list.len(), 1);
        assert!(close(e.list[0].avg_w.unwrap(), 240.0, 3.0));
        assert_eq!((e.reps(), e.is_set()), (None, false));
        assert_eq!(find(&ride(&reps_of(40, 290.0, 60, 7)), &[], &[], FTP, true), None);
        assert_eq!(found(&[], &[]), None);
        assert_eq!(find(&[300.0; 600], &[], &[], 0.0, false), None);
    }

    /// Watts rising or falling second by second.
    fn ramp(s: usize, from: f64, to: f64) -> Vec<f64> {
        (0..s).map(|i| from + (to - from) * i as f64 / s as f64).collect()
    }

    /// The lengths found, and those that matter.
    fn lengths(e: &Efforts) -> (Vec<u32>, Vec<u32>) {
        let of = |x: &Effort| (f64::from(x.ridden_s) / 5.0).round() as u32 * 5;
        (e.list.iter().map(of).collect(), e.main.iter().map(|&i| of(&e.list[i])).collect())
    }

    #[test]
    fn efforts_of_all_lengths_after_sprints() {
        // Each block rises to its own power.
        let sprints: Vec<f64> = (0..4).flat_map(|_| ride(&[(10, 420.0), (50, 110.0)])).collect();
        let p = [ride(&[(300, 110.0)]), sprints, ride(&[(300, 110.0), (300, 235.0), (180, 110.0)]), ramp(300, 190.0, 230.0),
            ride(&[(360, 232.0), (180, 110.0)]), ramp(700, 200.0, 270.0), ride(&[(320, 230.0), (400, 110.0)])].concat();
        let e = found(&p, &[]).unwrap();
        assert_eq!(lengths(&e), (vec![10, 10, 10, 10, 300, 660, 1020], vec![300, 660, 1020]));
        assert_eq!(e.reps(), None);
        // One other among eight doesn't hide the set; a second set does.
        let set = reps_of(60, 320.0, 120, 8);
        let one = [ride(&[(300, 120.0), (300, 230.0)]), ride(&set)].concat();
        assert_eq!(found(&one, &[]).unwrap().reps().map(|r| r.count), Some(8));
        let two = [ride(&reps_of(180, 240.0, 120, 3)), ride(&reps_of(120, 240.0, 120, 4))].concat();
        assert_eq!(found(&two, &[]).unwrap().reps(), None);
    }

    #[test]
    fn steps_below_threshold_count_when_they_stand_out() {
        let block = [ramp(600, 160.0, 195.0), ride(&[(120, 115.0), (60, 208.0), (120, 115.0)])].concat();
        let p = [ride(&[(400, 115.0), (60, 180.0), (60, 115.0), (60, 208.0), (120, 115.0)]), block.clone(), block].concat();
        assert_eq!(lengths(&found(&p, &[]).unwrap()).0, vec![60, 60, 600, 60, 600, 60]);
        // Next to hard efforts the easy one is the warm-up.
        let p = [ride(&[(400, 115.0), (120, 170.0), (120, 115.0)]), ride(&reps_of(180, 280.0, 180, 3))].concat();
        assert_eq!(lengths(&found(&p, &[]).unwrap()).0, vec![180; 3]);
    }

    #[test]
    fn a_short_stop_does_not_cut_an_effort() {
        for stop in [4, 12, 20] {
            let p = ride(&[(600, 140.0), (300, 240.0), (stop, 30.0), (180 - stop, 240.0), (240, 140.0), (480, 240.0), (600, 140.0)]);
            assert_eq!(lengths(&found(&p, &[]).unwrap()).0, vec![480, 480], "{stop} s");
        }
        // The easier riding before a step is not in it.
        let p = ride(&[(300, 90.0), (600, 165.0), (300, 250.0), (300, 120.0)]);
        assert_eq!(lengths(&found(&p, &[]).unwrap()).0, vec![300]);
    }

    /// A lap per part.
    fn laps_of(parts: &[(usize, f64)]) -> Vec<Lap> {
        let mut at = 0;
        let lap = |&(s, _): &(usize, f64)| {
            at += s;
            Lap { start: at - s, end: at, step_index: None }
        };
        parts.iter().map(lap).collect()
    }

    #[test]
    fn laps_on_the_road() {
        let outside = |parts: &[(usize, f64)], laps: &[Lap]| find(&ride(parts), &[], laps, FTP, true);
        // Over-unders, a lap for each part.
        let ou = [(600, 140.0), (120, 265.0), (180, 230.0), (120, 265.0), (300, 130.0), (120, 265.0), (180, 230.0), (120, 265.0), (600, 140.0)];
        let e = outside(&ou, &laps_of(&ou)).unwrap();
        assert_eq!((e.source, lengths(&e).0), (EffortSource::Laps, vec![420, 420]));
        // Sprints.
        let sprints: Vec<(usize, f64)> = std::iter::once((600, 140.0)).chain((0..5).flat_map(|_| [(15, 600.0), (180, 140.0)])).collect();
        let e = outside(&sprints, &laps_of(&sprints)).unwrap();
        assert_eq!((e.source, lengths(&e).0), (EffortSource::Laps, vec![15; 5]));
        assert_eq!(outside(&sprints, &[]), None);
        // Laps that start long before the effort: the power is used.
        let climbs = [(600, 140.0), (120, 140.0), (360, 290.0), (300, 130.0), (120, 140.0), (360, 290.0), (600, 140.0)];
        let late = laps_of(&[(600, 0.0), (480, 0.0), (300, 0.0), (480, 0.0), (600, 0.0)]);
        let e = outside(&climbs, &late).unwrap();
        assert_eq!((e.source, lengths(&e).0), (EffortSource::Power, vec![360, 360]));
    }

    #[test]
    fn laps_first_when_they_alternate() {
        let parts = reps_of(240, 260.0, 120, 4);
        let laps = laps_of(&parts);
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
        assert_eq!(e.reps().unwrap().count, 3);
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
