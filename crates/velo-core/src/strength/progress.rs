//! How far the rider is on each ladder, replayed from the sessions done: nothing else is
//! stored, so two devices with the same sessions agree.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::library::{Dose, Ladder, doses};
use super::{Equipment, LadderId, PlannedExercise, Work, ladder_of};
use crate::analytics::day::Day;

/// The rider's word on a done session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Feedback {
    TooHard,
    TooEasy,
}

/// A strength session that was done.
#[derive(Debug, Clone, PartialEq)]
pub struct DoneStrength {
    pub date: Day,
    pub legs: bool,
    /// As planned, the warm-up included.
    pub exercises: Vec<PlannedExercise>,
    pub feedback: Option<Feedback>,
    pub rpe: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Levels {
    by_ladder: BTreeMap<LadderId, u16>,
    /// Sessions that counted, by ladder.
    counted: BTreeMap<LadderId, u32>,
    legs: usize,
}

impl Levels {
    /// The index of the ladder's dose, with the equipment given; 0 when never trained.
    pub fn of(&self, id: LadderId) -> u16 {
        self.by_ladder.get(id).copied().unwrap_or(0)
    }

    /// Whether the next session done is the second of two.
    pub(super) fn one_left(&self, id: LadderId) -> bool {
        self.counted.get(id).is_some_and(|n| !n.is_multiple_of(2))
    }

    /// Leg sessions done so far, those too hard left out.
    pub fn done_legs(&self) -> usize {
        self.legs
    }
}

/// Days without any strength after which every ladder steps back a level.
const BREAK_DAYS: i32 = 14;
/// Garmin's effort from which a session adds no progress.
const HARD_RPE: u8 = 9;

/// Where a done exercise stands among the levels: its own, or the last one not above it.
fn position(l: &Ladder, doses: &[Dose], e: &PlannedExercise) -> u16 {
    let step = l.steps.iter().position(|s| s.exercise == e.exercise).unwrap_or(0);
    let (Work::Reps(target) | Work::Seconds(target)) = e.work;
    let at = Dose { step, load_g: e.load_g, target };
    doses.partition_point(|d| *d <= at).saturating_sub(1) as u16
}

/// The first level with a heavier weight, if any.
fn heavier(doses: &[Dose], level: u16) -> Option<u16> {
    let now = doses[usize::from(level)];
    doses.iter().position(|d| d.step == now.step && d.load_g > now.load_g).map(|i| i as u16)
}

/// The level of each ladder on `today`, among its [`doses`] with this equipment. Every second
/// session done with a ladder adds one, every one with a weight (a very hard one doesn't count).
/// "Too easy" adds one more, or goes to the next weight; "Too hard" takes one off instead and
/// starts the count of two again; a break of [`BREAK_DAYS`] takes one off. A session done with
/// another exercise or weight than expected, after a change of equipment, sets the level.
pub fn levels(done: &[DoneStrength], today: Day, gear: &Equipment) -> Levels {
    let mut order: Vec<&DoneStrength> = done.iter().collect();
    order.sort_by_key(|s| s.date);
    let mut out = Levels::default();
    let mut last: Option<Day> = None;
    let mut known: BTreeMap<LadderId, Vec<Dose>> = BTreeMap::new();
    let rest = |by: &mut BTreeMap<LadderId, u16>, last: Option<Day>, now: Day| {
        if last.is_some_and(|l| now.since(l) >= BREAK_DAYS) {
            by.values_mut().for_each(|v| *v = v.saturating_sub(1));
        }
    };
    for s in order {
        rest(&mut out.by_ladder, last, s.date);
        last = Some(s.date);
        let too_hard = s.feedback == Some(Feedback::TooHard);
        out.legs += usize::from(s.legs && !too_hard);
        for (e, l) in s.exercises.iter().filter_map(|e| ladder_of(&e.exercise).map(|l| (e, l))) {
            let doses = known.entry(l.id).or_insert_with(|| doses(l, gear));
            // Not with today's equipment.
            let Some(top) = doses.len().checked_sub(1) else { continue };
            let level = out.by_ladder.entry(l.id).or_default();
            let n = out.counted.entry(l.id).or_default();
            let now = doses[usize::from(*level)];
            if l.steps[now.step].exercise != e.exercise || now.load_g != e.load_g {
                *level = position(l, doses, e);
            }
            let loaded = l.steps[doses[usize::from(*level)].step].is_loaded();
            if too_hard {
                *n = 0;
                *level = level.saturating_sub(1);
                continue;
            }
            let more = (s.feedback == Some(Feedback::TooEasy)).then(|| heavier(doses, *level).filter(|_| loaded).unwrap_or(*level + 1));
            if s.rpe.is_none_or(|r| r < HARD_RPE) {
                *n += 1;
                *level += u16::from(loaded || n.is_multiple_of(2));
            }
            if let Some(m) = more {
                *level = if loaded { m.max(*level) } else { *level + 1 };
            }
            *level = (*level).min(top as u16);
        }
    }
    rest(&mut out.by_ladder, last, today);
    out
}
