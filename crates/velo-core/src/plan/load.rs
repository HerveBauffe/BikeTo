//! Where the recovery weeks go (D-35, D-53). The races and the plan's end fix some weeks
//! ([`skeleton`]); the others load in blocks of [`block_limits`] weeks, a recovery week
//! after each. [`BlockRule`] decides each week as the generator walks the weeks with the
//! projection (its first pass), and [`label`] names the loading weeks Base, Build, Peak.

use super::{Phase, PlanEvent, Priority};
use crate::analytics::day::Day;
use crate::profile::Experience;

/// A loading week "could not progress" when its target is this much (TSS) under the one
/// before: rounding noise is not a reason to recover.
const PROGRESS_EPS: f64 = 0.5;
/// A loading week ridden at this share of its asked load or less is its block's recovery
/// week (D-53).
pub(super) const LIGHT_SHARE: f64 = 0.65;

/// Loading weeks in a block: `(fewest before a recovery week, most)`.
pub(super) fn block_limits(e: Experience) -> (u32, u32) {
    match e {
        Experience::None | Experience::UnderOne => (2, 4),
        Experience::OneToThree | Experience::ThreePlus => (3, 5),
    }
}

/// Days of taper before a race at least: a main race 10, an important one 7, a minor one
/// none (D-61's lighter days only).
fn taper_days(priority: Priority) -> i32 {
    match priority {
        Priority::A => 10,
        Priority::B => 7,
        Priority::C => 0,
    }
}

/// Weeks holding taper days before a race (the race week counts unless the race is on its
/// Monday): the fewest giving the race its [`taper_days`]. Saturday main race 2 (12 days),
/// Monday 2 (14), Wednesday 3 (16); important race 2 on a Saturday (12) or a Wednesday
/// (9); minor race none.
pub(super) fn taper_weeks(race: Day, priority: Priority) -> u32 {
    let need = taper_days(priority);
    if need == 0 {
        return 0;
    }
    let before = race.weekday() as i32;
    let lead = ((need - before).max(0) as u32).div_ceil(7);
    lead + u32::from(before > 0)
}

/// The last week of the taper run week `i` starts: the run's end, or the first week holding
/// a race that tapers (each race gets its own run, even when two tapers touch).
pub(super) fn taper_run_end(tapers: &[bool], race_weeks: &[bool], i: usize) -> usize {
    let mut end = i;
    while tapers[end] && !race_weeks.get(end).copied().unwrap_or(false) && tapers.get(end + 1) == Some(&true) {
        end += 1;
    }
    end
}

pub(super) fn loading(p: Phase) -> bool {
    matches!(p, Phase::Base | Phase::Build | Phase::Peak)
}

/// The weeks the races and the plan's end fix (D-61): a segment ends with each
/// highest-priority race and the last one; it tapers over [`taper_weeks`] (the race week
/// and the weeks before it; a minor race's week loads instead), the week after a race
/// segment recovers (when the next segment has three weeks or more) and the taper never
/// takes that week. A plan without a race ends with a recovery week. Every other week is
/// free.
pub(super) struct Skeleton {
    pub fixed: Vec<Option<Phase>>,
    /// First week of each week's segment (a segment ends with a fixed week).
    seg_start: Vec<usize>,
}

pub(super) fn skeleton(n: u32, targets: &[PlanEvent], first_week: Day) -> Skeleton {
    let n = n as usize;
    let mut fixed = vec![None; n];
    let mut seg_start = vec![0; n];
    let Some(top) = targets.iter().map(|t| t.priority).min() else {
        if n > 0 {
            fixed[n - 1] = Some(Phase::Recovery);
        }
        return Skeleton { fixed, seg_start };
    };
    let week = |t: &PlanEvent| (t.date.since(first_week) / 7) as usize;
    let mut ends: Vec<(usize, &PlanEvent)> = targets
        .iter()
        .filter(|t| t.priority == top)
        .map(|t| (week(t), t))
        .collect();
    ends.dedup_by_key(|e| e.0);
    // Smaller races after the last main one: the plan runs to the last of them.
    if let (Some(&(w, _)), Some(last)) = (ends.last(), targets.last())
        && w + 1 < n
    {
        ends.push((n - 1, last));
    }
    let mut start = 0;
    for (end, race) in ends.into_iter().filter(|e| e.0 < n) {
        if end < start {
            continue;
        }
        for s in &mut seg_start[start..=end] {
            *s = start;
        }
        let recovers = start > 0 && end + 1 - start >= 3;
        if recovers {
            fixed[start] = Some(Phase::Recovery);
        }
        if race.priority == Priority::C {
            fixed[end] = Some(Phase::Peak);
        } else {
            let lead = taper_weeks(race.date, race.priority) - u32::from(race.date.weekday() > 0);
            let first = end.saturating_sub(lead as usize).max(start + usize::from(recovers));
            for f in &mut fixed[first.min(end)..=end] {
                *f = Some(Phase::Taper);
            }
        }
        start = end + 1;
    }
    Skeleton { fixed, seg_start }
}

impl Skeleton {
    fn len(&self) -> usize {
        self.fixed.len()
    }

    /// The first fixed week from `i` on.
    fn next_fixed(&self, i: usize) -> usize {
        (i..self.len())
            .find(|k| self.fixed[*k].is_some())
            .unwrap_or(self.len())
    }

    /// A free week's label while the blocks are not known yet: by its place in its segment
    /// (40/40/20, no Base after the first race).
    pub fn provisional(&self, i: usize) -> Phase {
        let (s, e) = (self.seg_start[i], self.next_fixed(i));
        let q = (i - s) as f64 / (e - s).max(1) as f64;
        match () {
            _ if q < 0.4 && s == 0 => Phase::Base,
            _ if q < 0.8 => Phase::Build,
            _ => Phase::Peak,
        }
    }
}

/// Base / Build / Peak: 40/40/20 of each segment's loading weeks, counted in order (no Base
/// after the first race). A week with `kept` set keeps its label, and the ones after it
/// never go back to an earlier one.
pub(super) fn label(phases: &[Phase], skel: &Skeleton, kept: &[bool]) -> Vec<Phase> {
    let rank = |p: Phase| match p {
        Phase::Base => 0,
        Phase::Build => 1,
        _ => 2,
    };
    let mut out = phases.to_vec();
    let mut i = 0;
    while i < phases.len() {
        let s = skel.seg_start[i];
        let e = (i..phases.len())
            .find(|k| skel.seg_start[*k] != s)
            .unwrap_or(phases.len());
        let weeks: Vec<usize> = (s..e).filter(|k| loading(phases[*k])).collect();
        let l = weeks.len();
        let base = if s == 0 {
            ((l as f64 * 0.4).round() as usize).max(1).min(l)
        } else {
            0
        };
        let peak = ((l as f64 * 0.2).round() as usize).min(l - base);
        let mut floor = 0;
        for (li, k) in weeks.into_iter().enumerate() {
            if kept[k] {
                floor = floor.max(rank(phases[k]));
                continue;
            }
            let want = match () {
                _ if li < base => Phase::Base,
                _ if li < l - peak => Phase::Build,
                _ => Phase::Peak,
            };
            out[k] = [Phase::Base, Phase::Build, Phase::Peak][rank(want).max(floor)];
        }
        i = e;
    }
    out
}

/// A week as the first pass laid it out, for [`BlockRule`].
#[derive(Debug, Clone, Copy)]
pub(super) struct WeekLoad {
    /// A loading week's load target (before the days around a race are eased).
    pub target: Option<f64>,
    /// Held down by the time available, not by the form floor or the ramp cap.
    pub short: bool,
}

/// Whether `r` free weeks, then a fixed week (`end_loads`: one that loads), can still make
/// blocks of `min..=max` loading weeks with a recovery week after each, the block under
/// way being `b` long. `seen`: a recovery week was placed in this segment, so the last
/// block needs `min` weeks too (`slack`: one less, before a light fixed week); without one
/// a short segment between two races stays as it is.
fn can_finish(b: u32, r: u32, seen: bool, end_loads: bool, slack: bool, (min, max): (u32, u32)) -> bool {
    if b > max {
        return false;
    }
    let m = max as usize;
    // ok[seen][b] with k weeks left, k = 0 first. A fixed week that loads (a minor race
    // ending the segment) is one more week of the last block.
    let mut ok: [Vec<bool>; 2] = if end_loads {
        [(0..=m).map(|b| b < m).collect(), (0..=m).map(|b| b < m && b as u32 + 1 >= min).collect()]
    } else {
        // `slack`: the last block may be one under the minimum (the maximum holds, D-53).
        let least = min.saturating_sub(u32::from(slack));
        [vec![true; m + 1], (0..=m).map(|b| b as u32 >= least).collect()]
    };
    for _ in 0..r {
        let prev = ok.clone();
        for s in 0..2 {
            for bb in 0..=m {
                let load = bb < m && prev[s][bb + 1];
                let rest = bb as u32 >= min && prev[1][0];
                ok[s][bb] = load || rest;
            }
        }
    }
    ok[usize::from(seen)][b as usize]
}

/// The first pass's phase rule (D-35, D-53). After the block minimum, the next week
/// recovers when the block could not progress (the form floor or the ramp cap held the last
/// loading week below the one before) or the rider is more tired than projected; the
/// maximum forces it; clearly fresher pushes a due one back a week (never past the
/// maximum). The first light week after the current one stays where the anchor has it
/// unless one of those reasons moves it, and then by one week at most; the weeks up to the
/// current one keep their stored phase. A loading week among those ridden at 65 % of its
/// asked load or less (a missed week) is its block's recovery week: the block restarts.
pub(super) struct BlockRule<'a> {
    skel: &'a Skeleton,
    limits: (u32, u32),
    /// The stored phase of the weeks that keep it (past ones and the current one).
    stored: Vec<Option<Phase>>,
    /// Loading weeks among those that ride too little to count as loading (past ones, or
    /// the current one with what is left of it): each is its block's recovery week.
    light: Vec<bool>,
    /// The current week (index).
    current: Option<usize>,
    /// The anchor's first light week after the current one.
    window: Option<usize>,
    tired: bool,
    fresh: bool,
    /// Loading weeks in the block under way.
    b: u32,
    /// A free recovery week was placed in this segment.
    seen: bool,
    /// A recovery week was pushed back: the next week takes it.
    delayed: bool,
    /// The first light week after the current one is placed.
    placed: bool,
}

impl<'a> BlockRule<'a> {
    pub fn new(
        skel: &'a Skeleton,
        limits: (u32, u32),
        stored: Vec<Option<Phase>>,
        light: Vec<bool>,
        current: Option<usize>,
        anchor: Option<&[Phase]>,
        (tired, fresh): (bool, bool),
    ) -> Self {
        let window = current.and_then(|c| {
            let a = anchor.filter(|a| a.len() == skel.len())?;
            (c + 1..a.len()).find(|k| !loading(a[*k]))
        });
        BlockRule {
            skel,
            limits,
            stored,
            light,
            current,
            window,
            tired,
            fresh,
            b: 0,
            seen: false,
            delayed: false,
            placed: current.is_none(),
        }
    }

    fn track(&mut self, i: usize, p: Phase) {
        let light = self.light.get(i).copied().unwrap_or(false);
        if loading(p) && !light {
            self.b += 1;
            return;
        }
        self.b = 0;
        self.seen = self.skel.fixed[i].is_none() && (p == Phase::Recovery || light);
        self.delayed = false;
        // A light current week stands for the anchor's next recovery week.
        if self.current.is_some_and(|c| i > c || (i == c && light)) {
            self.placed = true;
        }
    }

    /// Week `i`'s phase; `hist`: the weeks before it as laid out.
    pub fn decide(&mut self, i: usize, hist: &[WeekLoad]) -> Phase {
        if let Some(p) = self.stored.get(i).copied().flatten().or(self.skel.fixed[i]) {
            self.track(i, p);
            return p;
        }
        let (min, max) = self.limits;
        let b = self.b;
        let r = (self.skel.next_fixed(i) - i) as u32;
        let no_progress = b >= 2
            && i >= 2
            && match (hist[i - 1], hist[i - 2]) {
                (
                    WeekLoad {
                        target: Some(t),
                        short: false,
                        ..
                    },
                    WeekLoad {
                        target: Some(p), ..
                    },
                ) => t < p - PROGRESS_EPS,
                _ => false,
            };
        let next = self.current.is_some_and(|c| i == c + 1);
        let natural = b >= max || (b >= min && (no_progress || (next && self.tired)));
        // Up to the first light week after the current one, the anchor's place holds: one
        // week earlier for a reason, one week later at most.
        let window = self.window.filter(|_| !self.placed);
        let mut want = match window {
            Some(a) if i + 1 < a => b >= max,
            Some(a) if i + 1 == a => natural,
            Some(_) => true,
            None => natural,
        };
        if self.delayed {
            want = true;
            self.delayed = false;
        } else if want && next && self.fresh && b < max && window.is_none_or(|a| i <= a) {
            want = false;
            self.delayed = true;
        }
        let end_loads = self.skel.fixed.get(self.skel.next_fixed(i)).copied().flatten().is_some_and(loading);
        let fit = |slack: bool| {
            (
                b >= min && can_finish(0, r - 1, true, end_loads, slack, self.limits),
                can_finish(b + 1, r - 1, self.seen, end_loads, slack, self.limits),
            )
        };
        // When the blocks can't all keep the minimum, the last one before the taper (or the
        // plan's last light week) may be one under it: never past the maximum.
        let (can_rest, can_load) = match fit(false) {
            (false, false) => fit(true),
            f => f,
        };
        let rest = match (can_rest, can_load) {
            (true, true) => want,
            (true, false) => true,
            (false, true) => false,
            // No way to keep every block in range: rest at the maximum (never past it), or
            // when loading on would take a minor race's week past it.
            (false, false) => b >= max || (end_loads && b >= min && b + r + 1 > max),
        };
        let p = if rest {
            Phase::Recovery
        } else {
            self.skel.provisional(i)
        };
        self.track(i, p);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_race_ends_its_own_taper_run() {
        // Two races two weeks apart: four taper weeks in a row, two runs.
        let tapers = [false, true, true, true, true];
        let races = [false, false, true, false, true];
        assert_eq!(taper_run_end(&tapers, &races, 1), 2);
        assert_eq!(taper_run_end(&tapers, &races, 3), 4);
        // One week apart.
        let races = [false, false, true, true, false];
        assert_eq!(taper_run_end(&tapers[..4], &races[..4], 1), 2);
        assert_eq!(taper_run_end(&tapers[..4], &races[..4], 3), 3);
    }

    #[test]
    fn blocks_can_finish() {
        let l = (3, 5);
        // 7 free weeks then the last one: 3 + R + 3 only.
        assert!(can_finish(0, 7, false, false, false, l));
        assert!(!can_finish(4, 3, false, false, false, l));
        assert!(can_finish(3, 4, false, false, false, l));
        // A short segment between two races stays short; after a recovery it may not.
        assert!(can_finish(0, 2, false, false, false, l));
        assert!(!can_finish(0, 2, true, false, false, l));
        // Six free weeks: no 3–5 split, unless the last block may be one under (3 + R + 2).
        assert!(!can_finish(0, 6, false, false, false, l));
        assert!(can_finish(0, 6, false, false, true, l));
        assert!(!can_finish(0, 1, true, false, true, l));
        assert!(!can_finish(6, 0, false, false, false, l));
        // A segment ending on a loading week: that week counts in the last block.
        assert!(!can_finish(5, 0, false, true, false, l));
        assert!(can_finish(4, 0, false, true, false, l));
        assert!(!can_finish(1, 0, true, true, false, l));
    }

    #[test]
    fn eight_weeks_recover_in_week_four() {
        let skel = skeleton(8, &[], Day(0));
        let mut rule = BlockRule::new(&skel, (3, 5), vec![None; 8], vec![false; 8], None, None, (false, false));
        let mut hist = Vec::new();
        let mut out = Vec::new();
        for i in 0..8 {
            let p = rule.decide(i, &hist);
            hist.push(WeekLoad {
                target: loading(p).then_some(100.0 + i as f64),
                short: false,
            });
            out.push(p);
        }
        use Phase::*;
        assert_eq!(
            label(&out, &skel, &[false; 8]),
            vec![Base, Base, Build, Recovery, Build, Build, Peak, Recovery]
        );
    }

    #[test]
    fn a_block_that_stalls_recovers_after_the_minimum() {
        let skel = skeleton(16, &[], Day(0));
        let mut rule = BlockRule::new(&skel, (3, 5), vec![None; 16], vec![false; 16], None, None, (false, false));
        let mut hist: Vec<WeekLoad> = Vec::new();
        let targets = [400.0, 420.0, 410.0];
        for (i, t) in targets.iter().enumerate() {
            let p = rule.decide(i, &hist);
            assert!(loading(p));
            hist.push(WeekLoad {
                target: Some(*t),
                short: false,
            });
        }
        assert_eq!(rule.decide(3, &hist), Phase::Recovery);
    }
}
