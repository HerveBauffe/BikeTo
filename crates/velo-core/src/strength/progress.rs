//! How far the rider is on each ladder, replayed from the sessions done: nothing else is
//! stored, so two devices with the same sessions agree.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{LadderId, ladder_of, top_level};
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
    /// Garmin names, the warm-up included.
    pub exercises: Vec<String>,
    pub feedback: Option<Feedback>,
    pub rpe: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Levels {
    by_ladder: BTreeMap<LadderId, u16>,
    legs: usize,
}

impl Levels {
    /// The level on a ladder; 0 when never trained.
    pub fn of(&self, id: LadderId) -> u16 {
        self.by_ladder.get(id).copied().unwrap_or(0)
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

/// The level of each ladder on `today`. Every second session done with a ladder adds one
/// (a very hard one doesn't count), "Too easy" adds one more, "Too hard" takes one off
/// instead and starts the count of two again, and a break of [`BREAK_DAYS`] takes one off.
pub fn levels(done: &[DoneStrength], today: Day) -> Levels {
    let mut order: Vec<&DoneStrength> = done.iter().collect();
    order.sort_by_key(|s| s.date);
    let mut out = Levels::default();
    let mut counted: BTreeMap<LadderId, u32> = BTreeMap::new();
    let mut last: Option<Day> = None;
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
        for l in s.exercises.iter().filter_map(|e| ladder_of(e)) {
            let level = out.by_ladder.entry(l.id).or_default();
            let n = counted.entry(l.id).or_default();
            if too_hard {
                *n = 0;
                *level = level.saturating_sub(1);
            } else if s.rpe.is_none_or(|r| r < HARD_RPE) {
                *n += 1;
                *level += u16::from(n.is_multiple_of(2));
            }
            *level += u16::from(s.feedback == Some(Feedback::TooEasy));
            *level = (*level).min(top_level(l));
        }
    }
    rest(&mut out.by_ladder, last, today);
    out
}
