//! Heart rate for a ride BikeTo recorded without a strap, from the watch's recording of
//! the same ride (D-42).
//!
//! BikeTo's file has no pauses (its seconds follow each other) and does not say where they
//! were, while the watch keeps the clock time. Both recorded the trainer's power, so the
//! two are lined up on it: the shift between them starts near 0 and only grows, by the
//! length of each pause.

use super::fit_import::Track;
use crate::ride::Sample;

/// Power is compared over steps of this many seconds.
const STEP_S: i64 = 5;
/// The clocks and starts of the two devices differ by this much at most (s).
const MARGIN_S: i64 = 30;
/// Longer pauses (s) are not looked for.
const MAX_PAUSE_S: i64 = 7200;
/// Largest cost of one step (W), and the cost of a step the watch has no power for.
const MAX_DIFF_W: f64 = 100.0;
const NO_POWER_W: f64 = 50.0;
/// What a pause must save (W, summed over the steps) to be believed.
const PAUSE_COST_W: f64 = 300.0;

/// The watch's heart rate for each second of `ride` (`start_s` s since the Unix epoch,
/// `paused_s` of pauses in all); `None` when the watch has none for it.
pub fn heart_rate(ride: &[Sample], start_s: i64, paused_s: u32, watch: &Track) -> Option<Vec<Option<u8>>> {
    let shifts = shifts(ride, start_s, paused_s, watch);
    let hr: Vec<Option<u8>> = (0..ride.len())
        .map(|i| {
            let t = start_s + i as i64 + shifts[i / STEP_S as usize];
            let at = watch.times.binary_search(&t).ok()?;
            watch.samples[at].hr_bpm.filter(|h| *h > 0 && *h < 255)
        })
        .collect();
    hr.iter().any(Option::is_some).then_some(hr)
}

fn mean(it: impl Iterator<Item = f64>) -> Option<f64> {
    let (n, sum) = it.fold((0u32, 0.0), |(n, s), p| (n + 1, s + p));
    (n > 0).then(|| sum / f64::from(n))
}

/// Seconds to add to the ride's time to get the watch's, per step: the non-decreasing
/// shifts under which the powers differ least.
fn shifts(ride: &[Sample], start_s: i64, paused_s: u32, watch: &Track) -> Vec<i64> {
    let ours: Vec<Option<f64>> = ride.chunks(STEP_S as usize).map(|c| mean(c.iter().filter_map(|s| s.power_w))).collect();
    let cols = ((i64::from(paused_s).min(MAX_PAUSE_S) + 2 * MARGIN_S) / STEP_S) as usize + 1;
    let shift = |k: usize| k as i64 * STEP_S - MARGIN_S;
    let theirs: Vec<Option<f64>> = (0..ours.len() + cols)
        .map(|j| {
            let from = start_s + shift(j);
            let at = |t: i64| watch.times.partition_point(|&x| x < t);
            mean(watch.samples[at(from)..at(from + STEP_S)].iter().filter_map(|s| s.power_w))
        })
        .collect();

    // cost[k]: the best total so far with the current step at shift k; `came` leads back
    let mut cost: Vec<f64> = (0..cols).map(|k| shift(k).abs() as f64).collect();
    let mut came: Vec<u16> = Vec::with_capacity(ours.len() * cols);
    for (i, p) in ours.iter().enumerate() {
        let mut least = (f64::INFINITY, 0); // over the smaller shifts
        let mut next = Vec::with_capacity(cols);
        for (k, &stay) in cost.iter().enumerate() {
            let (before, from) = if least.0 + PAUSE_COST_W < stay { (least.0 + PAUSE_COST_W, least.1) } else { (stay, k) };
            let step = match (p, theirs[i + k]) {
                (Some(a), Some(b)) => (a - b).abs().min(MAX_DIFF_W),
                _ => NO_POWER_W,
            };
            next.push(before + step);
            came.push(from as u16);
            if stay < least.0 {
                least = (stay, k);
            }
        }
        cost = next;
    }
    let mut k = (0..cols).min_by(|a, b| cost[*a].total_cmp(&cost[*b])).unwrap_or(0);
    let mut out = vec![0; ours.len()];
    for i in (0..ours.len()).rev() {
        out[i] = shift(k);
        k = came[i * cols + k] as usize;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_792_224_000;

    fn sample(t_s: usize, power: Option<f64>, hr: Option<u8>) -> Sample {
        Sample { t_s: t_s as u32, power_w: power, cadence_rpm: None, hr_bpm: hr, speed_kmh: None, target_w: None, segment: None }
    }

    /// Steps of 4 min, 150 and 250 W, with a little noise.
    fn power(i: usize) -> f64 {
        (if (i / 240).is_multiple_of(2) { 150.0 } else { 250.0 }) + (i * 7 % 11) as f64
    }

    /// An hour's ride and its watch recording: the clock runs on for `len` s from second
    /// `at` for each pause, and each heart rate tells the ride's second it belongs to.
    fn recorded(pauses: &[(usize, usize)], watch_power: bool) -> (Vec<Sample>, Track) {
        let ride: Vec<Sample> = (0..3600).map(|i| sample(i, Some(power(i)), None)).collect();
        let mut watch = Track::default();
        let mut push = |p: f64, hr: u8| {
            let n = watch.samples.len();
            watch.samples.push(sample(n, watch_power.then_some(p), Some(hr)));
            watch.times.push(START + n as i64);
        };
        for i in 0..3600 {
            for _ in 0..pauses.iter().filter(|p| p.0 == i).map(|p| p.1).sum() {
                push(0.0, 90);
            }
            push(power(i) + 2.0, (100 + i / 40) as u8);
        }
        (ride, watch)
    }

    /// Seconds whose heart rate is not the ride's own (one beat of slack).
    fn wrong(hr: &[Option<u8>]) -> usize {
        hr.iter().enumerate().filter(|(i, h)| h.is_none_or(|h| (i32::from(h) - (100 + i / 40) as i32).abs() > 1)).count()
    }

    #[test]
    fn without_a_pause_the_clocks_agree() {
        let (ride, watch) = recorded(&[], true);
        assert_eq!(wrong(&heart_rate(&ride, START, 0, &watch).unwrap()), 0);
    }

    #[test]
    fn pauses_are_found_by_the_power() {
        let (ride, watch) = recorded(&[(1000, 400), (2500, 250)], true);
        let hr = heart_rate(&ride, START, 650, &watch).unwrap();
        assert!(wrong(&hr) <= 20, "{} s wrong", wrong(&hr));
    }

    #[test]
    fn without_power_on_the_watch_the_clock_decides() {
        let (ride, watch) = recorded(&[], false);
        assert_eq!(wrong(&heart_rate(&ride, START, 60, &watch).unwrap()), 0);
    }

    #[test]
    fn no_heart_rate_or_another_time_gives_none() {
        let (ride, mut watch) = recorded(&[], true);
        assert_eq!(heart_rate(&ride, START + 100_000, 0, &watch), None);
        watch.samples.iter_mut().for_each(|s| s.hr_bpm = None);
        assert_eq!(heart_rate(&ride, START, 0, &watch), None);
        assert_eq!(heart_rate(&[], START, 0, &watch), None);
    }
}
