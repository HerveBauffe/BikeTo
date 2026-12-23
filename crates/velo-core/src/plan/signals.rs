//! Training-derived signals (D-34). [`fatigue`] makes the plan ease today's hard session;
//! [`signals`] only warns, on a session the rider fixed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{PlannedSession, SessionKind, SessionStatus, session_states};
use crate::activity::Activity;
use crate::analytics::dashboard::FormNow;
use crate::analytics::day::Day;
use crate::generator::WorkoutKind;
use crate::workout::Workout;

/// Form % below this eases today's session.
pub const FORM_PCT_LOW: f64 = -35.0;
pub const MONOTONY_HIGH: f64 = 2.0;
/// RPE above the expected one by at least this much counts as "harder than it should".
pub const RPE_EXCESS: f64 = 1.5;
/// Rated rides looked at (days, today included) and needed.
pub const RPE_WINDOW_DAYS: i32 = 14;
pub const RPE_MIN_RIDES: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct SignalInput<'a> {
    pub form: Option<FormNow>,
    pub monotony: Option<f64>,
    pub activities: &'a [Activity],
    pub sessions: &'a [PlannedSession],
    pub library: &'a BTreeMap<String, Workout>,
    pub tz_offset_min: i32,
    pub today: Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalKind {
    FormLow,
    MonotonyHigh,
    RpeHigh,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    pub kind: SignalKind,
    pub value: f64,
    pub message: String,
}

/// Expected RPE of a ride from its IF and length:
/// `1 + 9 × clamp((IF − 0.45) / 0.65, 0, 1)` + 0.5 per hour beyond 2 h, capped at 10.
/// IF is the ride's own, else `√(load / (h × 100))`; `None` without either.
pub fn expected_rpe(a: &Activity) -> Option<f64> {
    let h = a.moving_s as f64 / 3600.0;
    let if_ = a
        .intensity_factor
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| {
            a.load()
                .filter(|_| h > 0.0)
                .map(|l| (l / (h * 100.0)).sqrt())
        })?;
    let base = 1.0 + 9.0 * ((if_ - 0.45) / 0.65).clamp(0.0, 1.0);
    Some((base + 0.5 * (h - 2.0).max(0.0)).min(10.0))
}

/// Signals for today; empty unless today has a planned session that is not done, not
/// eased and not a recovery ride. Thresholds: Form % < −35, monotony > 2.0;
/// `rpeHigh` when ≥ 3 rated cycling rides in the last 14 days exceed their expected
/// RPE by ≥ 1.5 and the mean excess over all rated rides is ≥ 1.5 (value = that mean).
pub fn signals(input: &SignalInput) -> Vec<Signal> {
    let today = input.today;
    let states = session_states(input.sessions, input.activities, input.library, input.tz_offset_min, today);
    let live: Vec<&PlannedSession> = input.sessions.iter().filter(|s| !s.deleted).collect();
    let has_session = live.iter().zip(&states).any(|(s, st)| {
        s.date == today
            && st.status == SessionStatus::Today
            && s.eased_from.is_none()
            && !s.is_strength()
            && s.role != super::Role::Recovery
            && !matches!(
                s.kind,
                SessionKind::Workout {
                    workout_kind: WorkoutKind::Recovery
                }
            )
    });
    if !has_session {
        return Vec::new();
    }
    load_signals(input)
}

/// Why today should be easy, if it should: form or RPE says the rider is
/// tired (monotony alone doesn't).
pub fn fatigue(input: &SignalInput) -> Option<String> {
    load_signals(input)
        .into_iter()
        .find(|s| s.kind != SignalKind::MonotonyHigh)
        .map(|s| match s.kind {
            SignalKind::FormLow => format!("your form is very low ({:.0} %)", s.value),
            _ => format!("your recent rides felt harder than they should (RPE +{:.1})", s.value),
        })
}

fn load_signals(input: &SignalInput) -> Vec<Signal> {
    let today = input.today;
    let mut out = Vec::new();
    if let Some(f) = input.form.filter(|f| f.form_pct < FORM_PCT_LOW) {
        out.push(Signal {
            kind: SignalKind::FormLow,
            value: f.form_pct,
            message: format!(
                "Form is very low ({:.0} %): an easier session may help you absorb the work.",
                f.form_pct
            ),
        });
    }
    if let Some(m) = input.monotony.filter(|m| *m > MONOTONY_HIGH) {
        out.push(Signal {
            kind: SignalKind::MonotonyHigh,
            value: m,
            message: format!("Training has been very uniform lately (monotony {m:.1}): an easier day adds variety."),
        });
    }
    if let Some(mean) = rpe_excess(input.activities, input.tz_offset_min, today) {
        out.push(Signal {
            kind: SignalKind::RpeHigh,
            value: mean,
            message: format!(
                "Recent rides felt harder than they should (RPE +{mean:.1} on average): you may be tired."
            ),
        });
    }
    out
}

/// The RPE signal: the mean excess over the expected RPE when ≥ 3 rated cycling rides in
/// the last 14 days exceed it by ≥ 1.5 and the mean over all rated rides is ≥ 1.5.
pub(super) fn rpe_excess(activities: &[Activity], tz_offset_min: i32, today: Day) -> Option<f64> {
    let from = today.shift(-(RPE_WINDOW_DAYS - 1));
    let excess: Vec<f64> = activities
        .iter()
        .filter(|a| !a.deleted && a.sport.is_cycling())
        .filter(|a| {
            let d = Day::of_ms(a.start_time, tz_offset_min);
            d >= from && d <= today
        })
        .filter_map(|a| Some(a.rpe? as f64 - expected_rpe(a)?))
        .collect();
    if excess.len() < RPE_MIN_RIDES {
        return None;
    }
    let over = excess.iter().filter(|e| **e >= RPE_EXCESS).count();
    let mean = excess.iter().sum::<f64>() / excess.len() as f64;
    (over >= RPE_MIN_RIDES && mean >= RPE_EXCESS).then_some(mean)
}
