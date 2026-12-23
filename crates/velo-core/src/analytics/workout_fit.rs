//! Lines the planned steps of a workout up with a recorded ride (D-55).
//!
//! Three strategies, tried in order, each giving every step the sample ranges
//! ("pieces") that were ridden for it:
//!
//! 1. **StepIndex**: the FIT laps carry the workout step they belong to (only
//!    when the caller trusts them, i.e. the ride was recorded by a device that
//!    followed this workout).
//! 2. **Laps**: one lap per step, in order. The first and last step are exempt
//!    from the duration check (open warm-up, open cool-down); one trailing lap
//!    after the last step belongs to no step.
//! 3. **Offset**: the plan's target trace is slid over the power of the ride and
//!    the best Pearson correlation wins. Power is smoothed with a *centred* 30 s
//!    rolling mean (missing samples count as 0), so a shifted copy of the plan
//!    peaks at its true offset rather than lagging behind it.
//!
//! Samples are 1 Hz, so a sample index is a second. Pure, no I/O.

use serde::Serialize;

use crate::workout::Segment;

/// A step is a hit within this fraction of its target power …
pub const HIT_TOLERANCE: f64 = 0.05;
/// … but never tighter than this many watts.
pub const HIT_MIN_W: f64 = 10.0;
/// A lap matches its planned step within this fraction of the planned duration …
pub const LAP_TOLERANCE: f64 = 0.10;
/// … but never tighter than this many seconds.
pub const LAP_MIN_S: f64 = 10.0;
/// Longest late start the offset search considers.
pub const MAX_OFFSET_S: usize = 900;
/// Weakest correlation accepted as "this ride follows this plan".
pub const MIN_CORRELATION: f64 = 0.3;

const SMOOTH_S: usize = 30;

/// A recorded lap: sample range (end exclusive) and, when the device wrote
/// one, the workout step it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lap {
    pub start: usize,
    pub end: usize,
    pub step_index: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AlignMethod {
    StepIndex,
    Laps,
    Offset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Hit,
    Under,
    Over,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepFit {
    /// Index into the workout's segments.
    pub segment: usize,
    /// Sample ranges ridden for this step, end exclusive; empty = not ridden.
    pub pieces: Vec<(usize, usize)>,
    pub target_start_w: Option<f64>,
    pub target_end_w: Option<f64>,
    pub planned_s: u32,
    pub actual_s: u32,
    /// Mean power over the pieces (samples without power are skipped).
    pub avg_w: Option<f64>,
    pub verdict: Option<Verdict>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutFit {
    pub method: AlignMethod,
    pub steps: Vec<StepFit>,
}

/// Aligns `segments` with the ride. `None` when no strategy fits (or there is
/// nothing to align). `ftp_w` turns FTP fractions into watts; without it the
/// steps carry no targets and no verdicts.
pub fn fit_workout(
    segments: &[Segment],
    ftp_w: Option<f64>,
    laps: &[Lap],
    power: &[Option<f64>],
    trust_step_index: bool,
) -> Option<WorkoutFit> {
    if segments.is_empty() {
        return None;
    }
    let (method, pieces) = by_step_index(segments, laps, trust_step_index)
        .map(|p| (AlignMethod::StepIndex, p))
        .or_else(|| by_laps(segments, laps).map(|p| (AlignMethod::Laps, p)))
        .or_else(|| by_offset(segments, ftp_w, power).map(|p| (AlignMethod::Offset, p)))?;

    let steps = segments
        .iter()
        .zip(pieces)
        .enumerate()
        .map(|(i, (seg, pieces))| step_fit(i, seg, ftp_w, clip(pieces, power.len()), power))
        .collect();
    Some(WorkoutFit { method, steps })
}

fn clip(pieces: Vec<(usize, usize)>, len: usize) -> Vec<(usize, usize)> {
    pieces
        .into_iter()
        .map(|(a, b)| (a.min(len), b.min(len)))
        .filter(|(a, b)| b > a)
        .collect()
}

fn by_step_index(
    segments: &[Segment],
    laps: &[Lap],
    trust: bool,
) -> Option<Vec<Vec<(usize, usize)>>> {
    if !trust || laps.is_empty() {
        return None;
    }
    let mut pieces = vec![Vec::new(); segments.len()];
    for lap in laps {
        let i = lap.step_index? as usize;
        pieces.get_mut(i)?.push((lap.start, lap.end));
    }
    Some(pieces)
}

fn by_laps(segments: &[Segment], laps: &[Lap]) -> Option<Vec<Vec<(usize, usize)>>> {
    let n = segments.len();
    if laps.len() != n && laps.len() != n + 1 {
        return None;
    }
    let inner_ok = (1..n.saturating_sub(1)).all(|k| {
        let planned = f64::from(segments[k].duration_s);
        let lap = laps[k].end.saturating_sub(laps[k].start) as f64;
        (lap - planned).abs() <= LAP_MIN_S.max(LAP_TOLERANCE * planned)
    });
    inner_ok.then(|| laps[..n].iter().map(|l| vec![(l.start, l.end)]).collect())
}

fn by_offset(
    segments: &[Segment],
    ftp_w: Option<f64>,
    power: &[Option<f64>],
) -> Option<Vec<Vec<(usize, usize)>>> {
    if power.iter().all(Option::is_none) {
        return None;
    }
    let planned = segments.iter().map(|s| s.end_s()).max()? as usize;
    // Correlation is scale-free, so FTP fractions do when there is no FTP.
    let scale = ftp_w.unwrap_or(1.0);
    let mut target = vec![0.0; planned];
    for seg in segments {
        for t in seg.start_s..seg.end_s() {
            let w = seg.power_at(f64::from(t) + 0.5).map_or(0.0, |p| p * scale);
            target[t as usize] = w;
        }
    }
    let smooth = rolling_mean(power);
    let max_offset = MAX_OFFSET_S.min(power.len().saturating_sub(planned));
    let mut best: Option<(usize, f64)> = None;
    for off in 0..=max_offset {
        let n = planned.min(smooth.len() - off);
        let Some(r) = pearson(&target[..n], &smooth[off..off + n]) else {
            continue;
        };
        if best.is_none_or(|(_, b)| r > b) {
            best = Some((off, r));
        }
    }
    let (off, r) = best?;
    (r >= MIN_CORRELATION).then(|| {
        segments
            .iter()
            .map(|s| vec![(s.start_s as usize + off, s.end_s() as usize + off)])
            .collect()
    })
}

/// Centred rolling mean over `SMOOTH_S` samples (shorter at the edges),
/// missing samples counting as 0.
fn rolling_mean(power: &[Option<f64>]) -> Vec<f64> {
    let n = power.len();
    let mut prefix = vec![0.0; n + 1];
    for (i, p) in power.iter().enumerate() {
        prefix[i + 1] = prefix[i] + p.unwrap_or(0.0);
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(SMOOTH_S / 2);
            let b = (i + SMOOTH_S / 2).min(n);
            (prefix[b] - prefix[a]) / (b - a) as f64
        })
        .collect()
}

/// Pearson correlation; `None` when either side is (nearly) constant.
fn pearson(x: &[f64], y: &[f64]) -> Option<f64> {
    let n = x.len() as f64;
    if x.len() < 2 {
        return None;
    }
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx).powi(2);
        syy += (b - my).powi(2);
    }
    // Variances per sample below 1e-6 W² are float noise, not signal.
    (sxx / n > 1e-6 && syy / n > 1e-6).then(|| sxy / (sxx * syy).sqrt())
}

fn step_fit(
    index: usize,
    seg: &Segment,
    ftp_w: Option<f64>,
    pieces: Vec<(usize, usize)>,
    power: &[Option<f64>],
) -> StepFit {
    let target_start_w = ftp_w.zip(seg.power_start).map(|(f, p)| f * p);
    let target_end_w = ftp_w
        .zip(seg.power_end.or(seg.power_start))
        .map(|(f, p)| f * p);
    let actual_s = pieces.iter().map(|(a, b)| b - a).sum::<usize>() as u32;
    let (sum, count) = pieces
        .iter()
        .flat_map(|&(a, b)| &power[a..b])
        .flatten()
        .fold((0.0, 0usize), |(s, c), w| (s + w, c + 1));
    let avg_w = (count > 0).then(|| sum / count as f64);
    let verdict = target_start_w
        .zip(target_end_w)
        .zip(avg_w)
        .map(|((a, b), avg)| {
            let target = (a + b) / 2.0;
            let tol = HIT_MIN_W.max(HIT_TOLERANCE * target);
            if avg < target - tol {
                Verdict::Under
            } else if avg > target + tol {
                Verdict::Over
            } else {
                Verdict::Hit
            }
        });
    StepFit {
        segment: index,
        pieces,
        target_start_w,
        target_end_w,
        planned_s: seg.duration_s,
        actual_s,
        avg_w,
        verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workout::SegmentKind;

    const FTP: f64 = 250.0;

    fn seg(start_s: u32, duration_s: u32, p0: f64, p1: f64) -> Segment {
        Segment {
            block: 0,
            kind: SegmentKind::Steady,
            rep: None,
            start_s,
            duration_s,
            power_start: Some(p0),
            power_end: Some(p1),
            cadence: None,
        }
    }

    /// Back-to-back steady segments `(duration_s, ftp fraction)`.
    fn plan(steps: &[(u32, f64)]) -> Vec<Segment> {
        let mut t = 0;
        steps
            .iter()
            .map(|&(d, p)| {
                let s = seg(t, d, p, p);
                t += d;
                s
            })
            .collect()
    }

    fn lap(start: usize, end: usize, step_index: Option<u32>) -> Lap {
        Lap {
            start,
            end,
            step_index,
        }
    }

    fn flat(w: f64, n: usize) -> Vec<Option<f64>> {
        vec![Some(w); n]
    }

    /// The plan's target trace in watts, one sample per second.
    fn trace(segs: &[Segment]) -> Vec<Option<f64>> {
        segs.iter()
            .flat_map(|s| {
                std::iter::repeat_n(s.power_start.map(|p| p * FTP), s.duration_s as usize)
            })
            .collect()
    }

    /// How the ride was aligned with the plan, if it was.
    fn method(segs: &[Segment], laps: &[Lap], seconds: usize, trusted: bool) -> Option<AlignMethod> {
        fit_workout(segs, Some(FTP), laps, &flat(200.0, seconds), trusted).map(|f| f.method)
    }

    fn interval_plan() -> Vec<Segment> {
        plan(&[(300, 0.5), (240, 1.0), (180, 0.6), (240, 0.95), (300, 0.5)])
    }

    #[test]
    fn step_index_handles_skip_back() {
        let segs = plan(&[(60, 0.5), (60, 0.8), (60, 1.0)]);
        let laps = [
            lap(0, 60, Some(0)),
            lap(60, 90, Some(1)),
            lap(90, 150, Some(1)),
            lap(150, 210, Some(2)),
        ];
        let fit = fit_workout(&segs, Some(FTP), &laps, &flat(200.0, 210), true).unwrap();
        assert_eq!(fit.method, AlignMethod::StepIndex);
        assert_eq!(fit.steps[1].pieces.len(), 2);
        assert_eq!(fit.steps[1].actual_s, 90);
        // the same laps from a source whose step numbers aren't trusted
        assert_ne!(method(&segs, &laps, 210, false), Some(AlignMethod::StepIndex));
    }

    #[test]
    fn step_index_out_of_range_is_inapplicable() {
        let segs = plan(&[(60, 0.5), (60, 0.8)]);
        let laps = [lap(0, 60, Some(0)), lap(60, 120, Some(7))];
        assert_ne!(method(&segs, &laps, 120, true), Some(AlignMethod::StepIndex));
    }

    #[test]
    fn laps_in_order_with_open_warmup_and_trailing_lap() {
        let segs = plan(&[(600, 0.5), (300, 1.0), (300, 0.6), (600, 0.5)]);
        let laps = [
            lap(0, 812, None),
            lap(812, 1117, None),
            lap(1117, 1413, None),
            lap(1413, 1823, None),
            lap(1823, 1843, None),
        ];
        let fit = fit_workout(&segs, Some(FTP), &laps, &flat(200.0, 1843), false).unwrap();
        assert_eq!(fit.method, AlignMethod::Laps);
        assert_eq!(fit.steps[0].actual_s, 812);
        assert_eq!(fit.steps[3].actual_s, 410);
    }

    #[test]
    fn laps_rejected_when_a_middle_lap_is_off() {
        let segs = plan(&[(600, 0.5), (300, 1.0), (300, 0.6), (600, 0.5)]);
        let laps = [
            lap(0, 812, None),
            lap(812, 1012, None),
            lap(1012, 1308, None),
            lap(1308, 1718, None),
        ];
        assert_ne!(method(&segs, &laps, 1718, false), Some(AlignMethod::Laps));
    }

    #[test]
    fn offset_finds_a_late_start() {
        let segs = interval_plan();
        let mut power = flat(100.0, 120);
        power.extend(trace(&segs));
        let fit = fit_workout(&segs, Some(FTP), &[], &power, false).unwrap();
        assert_eq!(fit.method, AlignMethod::Offset);
        let start = fit.steps[0].pieces[0].0;
        assert!((118..=122).contains(&start), "start {start}");
        assert_eq!(fit.steps[1].verdict, Some(Verdict::Hit));
    }

    #[test]
    fn offset_short_ride_leaves_last_steps_unridden() {
        let segs = interval_plan();
        let power = trace(&segs)[..630].to_vec();
        let fit = fit_workout(&segs, Some(FTP), &[], &power, false).unwrap();
        assert_eq!(fit.method, AlignMethod::Offset);
        assert!(!fit.steps[0].pieces.is_empty());
        for step in &fit.steps[3..] {
            assert!(step.pieces.is_empty());
            assert_eq!(step.verdict, None);
        }
    }

    #[test]
    fn offset_gives_up_on_unrelated_ride() {
        let segs = interval_plan();
        assert_eq!(
            fit_workout(&segs, Some(FTP), &[], &flat(150.0, 1500), false),
            None
        );
        assert_eq!(
            fit_workout(&segs, Some(FTP), &[], &vec![None; 1500], false),
            None
        );
    }

    #[test]
    fn verdicts() {
        let segs = plan(&[(60, 1.0)]);
        let verdict = |w: f64, ftp: Option<f64>| {
            let laps = [lap(0, 60, None)];
            fit_workout(&segs, ftp, &laps, &flat(w, 60), false)
                .unwrap()
                .steps[0]
                .verdict
        };
        assert_eq!(verdict(240.0, Some(FTP)), Some(Verdict::Hit));
        assert_eq!(verdict(230.0, Some(FTP)), Some(Verdict::Under));
        assert_eq!(verdict(270.0, Some(FTP)), Some(Verdict::Over));
        assert_eq!(verdict(240.0, None), None);
    }
}
