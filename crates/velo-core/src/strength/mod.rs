//! Strength sessions for cycling (D-63): the exercise library, the progression and the
//! placement around the rides. Pure, deterministic, no I/O. The sessions run on the watch.

use serde::{Deserialize, Serialize};

mod library;
mod place;
mod progress;

pub use library::{LADDERS, Ladder, LadderId, Slot, Step, at_level, build, duration_min, ladder_of, top_level};
pub use place::{RideDay, StrengthInput, StrengthLayout, lay_out, ride_days};
pub use progress::{DoneStrength, Feedback, Levels, levels};

/// Which session it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StrengthSession {
    Legs,
    /// The same exercises with 2 sets, in recovery weeks.
    ShortLegs,
    /// Front, trunk, leg raise, pull.
    CoreA,
    /// Side, back, hip, push.
    CoreB,
}

impl StrengthSession {
    pub fn title(self) -> &'static str {
        match self {
            StrengthSession::Legs => "Legs",
            StrengthSession::ShortLegs => "Short legs",
            StrengthSession::CoreA => "Core A",
            StrengthSession::CoreB => "Core B",
        }
    }

    /// The session a recording is named after, if any.
    pub fn from_title(name: &str) -> Option<Self> {
        let all = [Self::Legs, Self::ShortLegs, Self::CoreA, Self::CoreB];
        all.into_iter().find(|k| k.title().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_legs(self) -> bool {
        matches!(self, StrengthSession::Legs | StrengthSession::ShortLegs)
    }
}

/// What a set asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Work {
    Reps(u16),
    Seconds(u16),
}

/// One exercise of a planned session, as shown and as sent to the watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedExercise {
    /// Garmin's `CATEGORY/NAME`.
    pub exercise: String,
    pub label: String,
    pub cue: String,
    pub sets: u8,
    /// For one side when `per_side`.
    pub work: Work,
    pub per_side: bool,
    /// Rest after each set (s).
    pub rest_s: u16,
}

#[cfg(test)]
mod tests;
