//! Where the rider stands on every movement, for the Strength page (D-63).

use serde::Serialize;

use super::library::{Dose, dosed, doses, ladders_for, slots};
use super::{Equipment, Levels, PlannedExercise, Slot, StrengthSession};

/// An exercise, or a weight of it, on the way up.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rung {
    pub label: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_g: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Movement {
    pub title: &'static str,
    pub session: StrengthSession,
    /// In the sessions now; its turn comes in another block otherwise.
    pub current: bool,
    pub now: PlannedExercise,
    /// `None` at the top.
    pub next: Option<PlannedExercise>,
    /// Sessions to do before `next`.
    pub sessions_left: u8,
    pub rungs: Vec<Rung>,
    /// Index of the rung `now` is on.
    pub at: usize,
}

fn title(s: Slot) -> &'static str {
    match s {
        Slot::Jump => "Jump",
        Slot::Squat => "Squat",
        Slot::SingleLeg => "One leg",
        Slot::Hinge => "Glutes and hamstrings",
        Slot::Calf => "Calves",
        Slot::Front => "Front",
        Slot::Trunk => "Trunk",
        Slot::LegRaise => "Leg raise",
        Slot::Pull => "Pull",
        Slot::Side => "Side",
        Slot::Back => "Back",
        Slot::Hip => "Hips",
        Slot::Push => "Push",
    }
}

/// Every movement with this equipment, those of the training block `block` marked.
pub fn overview(levels: &Levels, gear: &Equipment, block: usize) -> Vec<Movement> {
    let mut out = vec![];
    for session in [StrengthSession::Legs, StrengthSession::CoreA, StrengthSession::CoreB] {
        for slot in slots(session) {
            let ladders = ladders_for(*slot, gear);
            for (i, l) in ladders.iter().enumerate() {
                let doses = doses(l, gear);
                let level = usize::from(levels.of(l.id)).min(doses.len() - 1);
                let mut on: Vec<Dose> = doses.clone();
                on.dedup_by_key(|d| (d.step, d.load_g));
                let at = on.iter().rposition(|d| (d.step, d.load_g) <= (doses[level].step, doses[level].load_g)).unwrap_or(0);
                let loaded = l.steps[doses[level].step].is_loaded();
                out.push(Movement {
                    title: title(*slot),
                    session,
                    current: i == block % ladders.len(),
                    now: dosed(l, doses[level], 3),
                    next: doses.get(level + 1).map(|d| dosed(l, *d, 3)),
                    sessions_left: if loaded || levels.one_left(l.id) { 1 } else { 2 },
                    rungs: on.iter().map(|d| Rung { label: l.steps[d.step].label, load_g: d.load_g }).collect(),
                    at,
                });
            }
        }
    }
    out
}
