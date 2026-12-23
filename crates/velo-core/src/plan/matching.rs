//! Session status, computed on the fly from the activity list (D-35).

use std::collections::BTreeMap;

use super::resemble::same_name;
use super::{PlannedSession, SessionKind, SessionState, SessionStatus, resembles};
use crate::activity::{Activity, Sport};
use crate::analytics::day::Day;
use crate::workout::Workout;

fn cycling(a: &Activity) -> bool {
    a.sport.is_cycling()
}

/// Whether `a` is of the session's sport: strength for strength (D-63), else a ride.
fn right_sport(s: &PlannedSession, a: &Activity) -> bool {
    if s.is_strength() { a.sport == Sport::Strength } else { cycling(a) }
}

/// Whether `s` and `a` are explicitly linked (`a.session_id` or `s.activity_id`).
/// A ride the session refused, or of another sport, is never linked to it.
pub(super) fn links(s: &PlannedSession, a: &Activity) -> bool {
    right_sport(s, a)
        && !s.refused.contains(&a.id)
        && (a.session_id.as_deref() == Some(s.id.as_str()) || s.activity_id.as_deref() == Some(a.id.as_str()))
}

/// One state per non-deleted session, in input order. Matching, each activity used
/// once: (1) explicit links, `session.activity_id` first ("Count this ride") then
/// `activity.session_id`; (2) same local day, cycling family (indoor or outdoor, D-46; strength for strength),
/// not linked to another session, not refused by the session, and resembling it
/// ([`resembles`]): the largest load. `library` gives the workout of library sessions.
/// A matched session is done even if marked skipped; otherwise skipped wins over
/// missed (before today). Today's is `missed` too once the day has a ride and the plan
/// may move it (not [`fixed`](super::fixed)): replan makes it up on another day, so it
/// is not counted twice; strength stays open, it is done after the ride. Otherwise today's and future sessions are `today` / `planned`.
pub fn session_states(
    sessions: &[PlannedSession],
    activities: &[Activity],
    library: &BTreeMap<String, Workout>,
    tz_offset_min: i32,
    today: Day,
) -> Vec<SessionState> {
    let sessions: Vec<&PlannedSession> = sessions.iter().filter(|s| !s.deleted).collect();
    let acts: Vec<&Activity> = activities.iter().filter(|a| !a.deleted).collect();
    let mut used = vec![false; acts.len()];
    let mut matched: Vec<Option<usize>> = vec![None; sessions.len()];

    // 1. Explicit links: the session's own pick first, so "Count this ride" wins over
    // a ride's `session_id` pointing elsewhere. A refused ride is never linked.
    for pass in 0..2 {
        for (si, s) in sessions.iter().enumerate() {
            if matched[si].is_some() {
                continue;
            }
            let found = acts.iter().enumerate().position(|(ai, a)| {
                !used[ai]
                    && right_sport(s, a)
                    && !s.refused.contains(&a.id)
                    && if pass == 0 {
                        s.activity_id.as_deref() == Some(a.id.as_str())
                    } else {
                        a.session_id.as_deref() == Some(s.id.as_str())
                    }
            });
            if let Some(ai) = found {
                used[ai] = true;
                matched[si] = Some(ai);
            }
        }
    }
    // Activities that point at some other session, or that a session points at, are taken.
    // A session that refused the ride does not hold it.
    let linked = |a: &Activity| sessions.iter().any(|s| links(s, a));
    // Strength of the day: a recording goes to the session of its name, else to the one of
    // the closest length, whatever order the sessions come in.
    let mut pairs: Vec<_> = Vec::new();
    for (si, s) in sessions.iter().enumerate().filter(|(si, s)| s.is_strength() && matched[*si].is_none()) {
        for (ai, a) in acts.iter().enumerate() {
            let fits = !used[ai]
                && right_sport(s, a)
                && !linked(a)
                && !s.refused.contains(&a.id)
                && resembles(s, None, a)
                && Day::of_ms(a.start_time, tz_offset_min) == s.date;
            if fits {
                let named = a.workout_name.as_deref().is_some_and(|n| same_name(n, &s.title));
                pairs.push(((!named, s.skipped, (s.duration_min * 60).abs_diff(a.moving_s), &s.id, &a.id), si, ai));
            }
        }
    }
    pairs.sort();
    for (_, si, ai) in pairs {
        if matched[si].is_none() && !used[ai] {
            used[ai] = true;
            matched[si] = Some(ai);
        }
    }
    // 2. Same day, in date order; on a day, group rides claim first, then sessions that are not skipped.
    let mut order: Vec<usize> = (0..sessions.len()).collect();
    order.sort_by_key(|i| {
        let s = sessions[*i];
        (s.date, !matches!(s.kind, SessionKind::GroupRide { .. }), s.skipped)
    });
    for si in order {
        if matched[si].is_some() {
            continue;
        }
        let s = sessions[si];
        let workout = match &s.kind {
            _ if s.workout.is_some() => s.workout.as_ref(),
            SessionKind::Library { workout_id } => library.get(workout_id),
            _ => None,
        };
        let best = acts
            .iter()
            .enumerate()
            .filter(|(ai, a)| {
                !used[*ai]
                    && right_sport(s, a)
                    && !linked(a)
                    && !s.refused.contains(&a.id)
                    && resembles(s, workout, a)
                    && Day::of_ms(a.start_time, tz_offset_min) == s.date
            })
            .max_by(|(ai, a), (bi, b)| {
                a.load()
                    .unwrap_or(0.0)
                    .total_cmp(&b.load().unwrap_or(0.0))
                    // Ties: the earlier activity in the list.
                    .then(bi.cmp(ai))
            })
            .map(|(ai, _)| ai);
        if let Some(ai) = best {
            used[ai] = true;
            matched[si] = Some(ai);
        }
    }

    let ridden_today = acts.iter().any(|a| cycling(a) && Day::of_ms(a.start_time, tz_offset_min) == today);
    sessions
        .iter()
        .zip(matched)
        .map(|(s, m)| {
            let a = m.map(|i| acts[i]);
            let status = if a.is_some() {
                SessionStatus::Done
            } else if s.skipped {
                SessionStatus::Skipped
            } else if s.date < today || (s.date == today && ridden_today && !s.is_strength() && !super::fixed(s)) {
                SessionStatus::Missed
            } else if s.date == today {
                SessionStatus::Today
            } else {
                SessionStatus::Planned
            };
            SessionState {
                id: s.id.clone(),
                status,
                activity_id: a.map(|a| a.id.clone()),
                done_tss: a.and_then(Activity::load),
                can_ease: super::can_ease(s, super::ease_base(s), status == SessionStatus::Done),
            }
        })
        .collect()
}
