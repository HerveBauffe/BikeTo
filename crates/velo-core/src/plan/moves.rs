//! "Another day": which day suits a session that has to move.

use serde::Serialize;

use super::{DaySlot, PlannedSession, Role};
use crate::analytics::day::Day;

/// A day the session could go to.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveDay {
    pub date: Day,
    /// The time available that day.
    pub slot: DaySlot,
    /// The live rides planned that day, skipped ones left out.
    pub rides: Vec<PlannedSession>,
    /// Already ridden.
    pub ridden: bool,
}

/// One line of "Another day".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayOption {
    pub date: Day,
    /// Titles of the rides planned that day (empty: free).
    pub planned: Vec<String>,
    /// What to know before choosing it.
    pub note: Option<String>,
    /// The day that suits it best (at most one).
    pub best: bool,
}

/// A day costing this much or more is never the best one.
const TOO_BAD: i32 = 60;

/// The days `session` can move to, in order: `days` without its own, and without those
/// already ridden or with a race. The best is the one that disturbs least: free, with enough
/// time, no hard day beside a hard session, soon.
pub fn day_options(session: &PlannedSession, days: &[MoveDay]) -> Vec<DayOption> {
    let others = |d: Day| {
        days.iter().filter(move |x| x.date == d).flat_map(|x| &x.rides).filter(|s| s.id != session.id)
    };
    let hard_on = |d: Day| others(d).find(|s| s.is_hard());
    let mut out: Vec<(i32, DayOption)> = Vec::new();
    for d in days.iter().filter(|d| d.date != session.date && !d.ridden) {
        if others(d.date).any(|s| s.role == Role::Event) {
            continue;
        }
        let planned: Vec<String> = others(d.date).map(|s| s.title.clone()).collect();
        let mut cost = d.date.since(session.date).abs();
        let mut note = None;
        if hard_on(d.date).is_some() {
            cost += 50;
        } else if !planned.is_empty() {
            cost += 15;
        }
        if !d.slot.is_ride() {
            cost += 10;
        } else if d.slot.min() < session.duration_min {
            cost += 20;
            note = Some(format!("You have {} that day", hm(d.slot.min())));
        }
        if session.is_hard() {
            if let Some(s) = hard_on(d.date.shift(1)) {
                cost += 40;
                note = Some(format!("The day before {}", s.title));
            } else if let Some(s) = hard_on(d.date.shift(-1)) {
                cost += 40;
                note = Some(format!("The day after {}", s.title));
            }
        }
        out.push((cost, DayOption { date: d.date, planned, note, best: false }));
    }
    if let Some((_, best)) = out.iter_mut().filter(|(c, _)| *c < TOO_BAD).min_by_key(|(c, o)| (*c, o.date)) {
        best.best = true;
        best.note = Some(match (&best.note, best.planned.is_empty(), session.is_hard()) {
            // "The day before …", "You have …"
            (Some(n), ..) => format!("Fits best. {n}"),
            (None, true, true) => "Fits best: free, with no hard day beside it".into(),
            (None, true, false) => "Fits best: nothing planned".into(),
            (None, false, _) => "Fits best: only an easy ride gives way".into(),
        });
    }
    out.into_iter().map(|(_, o)| o).collect()
}

fn hm(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m:02}"),
    }
}
