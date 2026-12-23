//! The rider's time, day by day (D-37): the next 7 days, planned like an agenda.

use serde::{Deserialize, Serialize};

use super::{DaySlot, Plan};
use crate::analytics::day::Day;

/// Days in the rolling window (today included).
pub const WINDOW_DAYS: i32 = 7;
/// `availability/{date}`: the rider's slot for one date (D-37, D-09: the id is the date).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub date: Day,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub slot: DaySlot,
}

/// The live override for `day`, if any (the newest when a sync brought two).
pub fn override_on(overrides: &[Availability], day: Day) -> Option<DaySlot> {
    overrides
        .iter()
        .filter(|a| a.date == day && !a.deleted)
        .max_by_key(|a| a.updated_at)
        .map(|a| a.slot)
}

/// The slot in force on `day`: its availability override, else the plan's grid on
/// that date.
pub fn slot_in_force(plan: &Plan, overrides: &[Availability], day: Day) -> DaySlot {
    override_on(overrides, day).unwrap_or_else(|| plan.slot_on(day))
}
