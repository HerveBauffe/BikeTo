//! `.zwo` file names for the plan export (src-tauri writes the zip).

use super::{Plan, PlannedSession, SessionKind};
use crate::workout::Workout;

/// File-name-safe title: letters, digits and `-` kept, everything else becomes `_`
/// (runs collapsed, trimmed).
fn safe(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            out.push(c);
        } else if c == '×' {
            out.push('x');
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let t = out.trim_matches('_');
    if t.is_empty() {
        "Workout".into()
    } else {
        t.to_string()
    }
}

/// `WeekNN/WeekNN_DayN_Title.zwo` (Day 1 = Monday) for the plan's workout and
/// test sessions that have an embedded workout, in date order. The week is the plan
/// week of the session's current date; sessions outside the plan's weeks are left out.
/// A second file on the same day gets `_2`, and so on.
pub fn export_names(plan: &Plan, sessions: &[PlannedSession]) -> Vec<(String, Workout)> {
    let mut list: Vec<&PlannedSession> = sessions
        .iter()
        .filter(|s| {
            !s.deleted
                && s.plan_id.as_deref() == Some(plan.id.as_str())
                && matches!(s.kind, SessionKind::Workout { .. } | SessionKind::FtpTest)
                && s.workout.is_some()
        })
        .collect();
    list.sort_by_key(|s| s.date);
    let mut out: Vec<(String, Workout)> = Vec::new();
    for s in list {
        let Some(week) = plan.week_of(s.date) else {
            continue;
        };
        let w = week.index;
        let day = s.date.weekday() + 1;
        let base = format!("Week{w:02}/Week{w:02}_Day{day}_{}", safe(&s.title));
        let mut name = format!("{base}.zwo");
        let mut k = 2;
        while out.iter().any(|(n, _)| *n == name) {
            name = format!("{base}_{k}.zwo");
            k += 1;
        }
        out.push((name, s.workout.clone().expect("filtered")));
    }
    out
}
