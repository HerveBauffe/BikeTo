//! Today's actions: Easier and its undo. Move and Skip only change `date` / `skipped`
//! (done by src-tauri).

use super::generate::{build_workout, session_seed};
use super::{EasedFrom, PlannedSession, Role, SessionKind, session_if_band, tss_at};
use crate::generator::{RiderProfile, WorkoutKind as K};
use crate::profile::TrainingProfile;

/// How hard a kind is (higher = harder); Easier never returns a higher rank.
pub fn kind_rank(k: K) -> u8 {
    match k {
        K::Recovery => 0,
        K::Endurance | K::Openers => 1,
        K::Tempo => 2,
        K::SweetSpot => 3,
        K::Mixed | K::Threshold => 4,
        K::Vo2max => 5,
        K::Anaerobic => 6,
    }
}

/// One step easier (Recovery stays Recovery).
pub(super) fn step_down(k: K) -> K {
    match k {
        K::Anaerobic => K::Vo2max,
        K::Vo2max => K::Threshold,
        K::Threshold => K::SweetSpot,
        K::SweetSpot => K::Tempo,
        K::Mixed => K::SweetSpot,
        K::Tempo => K::Endurance,
        K::Openers => K::Endurance,
        K::Endurance | K::Recovery => K::Recovery,
    }
}

/// The kind Easier steps down from, without outside knowledge: a generated workout's
/// kind; a recovery-role library session → Recovery; a key library session →
/// Threshold, another library session → Endurance. `None` = a test or an event: Easier makes an endurance ride of it (or a recovery ride when that is not
/// easier). src-tauri passes the library workout's category instead for library
/// sessions ([`ease_from_kind`]).
pub fn ease_base(session: &PlannedSession) -> Option<K> {
    match &session.kind {
        SessionKind::Workout { workout_kind } => Some(*workout_kind),
        _ if session.role == Role::Recovery => Some(K::Recovery),
        SessionKind::Library { .. } => match session.role {
            Role::Key => Some(K::Threshold),
            Role::Test => None,
            _ => Some(K::Endurance),
        },
        SessionKind::FtpTest | SessionKind::Event | SessionKind::GroupRide { .. } | SessionKind::Strength { .. } => None,
    }
}

/// Whether "Easier" is offered: not done, not an event, some target TSS, and not
/// already a recovery ride at intensity 1 (the floor). Easier always gives a lower TSS
/// and never a harder kind, so anything else gets easier.
pub fn can_ease(session: &PlannedSession, base: Option<K>, done: bool) -> bool {
    !done
        && !session.deleted
        && !matches!(session.kind, SessionKind::Event | SessionKind::GroupRide { .. })
        && session.target_tss >= 1.0
        && !(base == Some(K::Recovery) && session.intensity <= 1)
}

/// [`ease_from_kind`] with [`ease_base`].
pub fn ease(
    session: &PlannedSession,
    rider: &RiderProfile,
    profile: &TrainingProfile,
) -> PlannedSession {
    ease_from_kind(session, ease_base(session), rider, profile)
}

fn original(s: &PlannedSession) -> EasedFrom {
    EasedFrom {
        kind: s.kind.clone(),
        title: s.title.clone(),
        target_tss: s.target_tss,
        intensity: s.intensity,
        workout: s.workout.clone(),
        format_id: s.format_id.clone(),
        duration_min: Some(s.duration_min),
    }
}

/// "Easier": same date and duration; the kind steps down from `base` (Anaerobic →
/// VO2max → Threshold → Sweet spot → Tempo → Endurance → Recovery; Mixed → Sweet spot;
/// Recovery stays Recovery; `None` — a test or an event — → Endurance), and
/// further while the lower target doesn't fill the kind's band for the duration
/// (a lighter session is never made harder); intensity −1 (≥ 1); target TSS × 0.8,
/// regenerated with the generator. The result's TSS never exceeds the original's: when
/// the generator can't get under it, lower intensities, lower kinds and finally a
/// shorter recovery ride are tried. The role is kept (so [`undo_ease`] restores
/// everything). `eased_from` keeps the first original only. `updated_at` is left to the
/// caller.
pub fn ease_from_kind(
    session: &PlannedSession,
    base: Option<K>,
    rider: &RiderProfile,
    profile: &TrainingProfile,
) -> PlannedSession {
    let limit = session.target_tss.max(0.0);
    let target = limit * 0.8;
    let dur = session.duration_min;
    let mut kind = base.map_or(K::Endurance, step_down);
    while kind != K::Recovery && target < tss_at(dur, session_if_band(kind).0) {
        kind = step_down(kind);
    }
    let intensity = session.intensity.saturating_sub(1).max(1);

    // Candidates, easiest last: the kind at decreasing intensities, then lower kinds,
    // then shorter recovery rides.
    let mut tries: Vec<(K, u8, u32)> = Vec::new();
    let mut k = kind;
    loop {
        tries.extend((1..=intensity).rev().map(|i| (k, i, dur)));
        if k == K::Recovery {
            break;
        }
        k = step_down(k);
    }
    let mut d = dur;
    while d > 30 {
        d = (d.saturating_sub(15) / 15 * 15).max(30);
        tries.push((K::Recovery, 1, d));
    }
    let seed = session_seed(session);
    let mut pick = None;
    for (k, i, d) in tries {
        let g = build_workout(k, d, i, target, rider, profile, seed, None, &[], None);
        let ok = round1(g.tss) <= limit;
        pick = Some((k, i, d, g));
        if ok {
            break;
        }
    }
    let (kind, intensity, dur, g) = pick.expect("at least one candidate");

    let mut out = session.clone();
    if out.eased_from.is_none() {
        out.eased_from = Some(original(session));
    }
    out.kind = SessionKind::Workout { workout_kind: kind };
    out.intensity = intensity;
    out.duration_min = dur;
    out.target_tss = round1(g.tss).min(limit);
    out.title = g.workout.name.clone();
    out.format_id = Some(g.format_id);
    out.workout = Some(g.workout);
    out
}

/// Shortest session "Less time" makes.
pub const MIN_SHORT_MIN: u32 = 20;

/// Whether "Less time" is offered: a generated ride that can still get shorter. A library
/// workout, a test, a race, a group ride and strength have a length of their own.
pub fn can_shorten(session: &PlannedSession) -> bool {
    !session.deleted && matches!(session.kind, SessionKind::Workout { .. }) && session.duration_min > MIN_SHORT_MIN
}

/// "Less time": the same session in `minutes`. Kind, intensity and format stay, so a hard
/// session loses intervals and not intensity; the load follows the time. `None` when it
/// can't be done ([`can_shorten`]) or `minutes` isn't shorter. An eased session stays as
/// easy as it is, and what its undo brings back is shortened too. `updated_at` and `pinned` are left to the caller.
pub fn shorten(session: &PlannedSession, minutes: u32, rider: &RiderProfile, profile: &TrainingProfile) -> Option<PlannedSession> {
    let SessionKind::Workout { workout_kind: kind } = session.kind else { return None };
    if !can_shorten(session) || !(MIN_SHORT_MIN..session.duration_min).contains(&minutes) {
        return None;
    }
    let (lo, hi) = session_if_band(kind);
    let hours = f64::from(session.duration_min) / 60.0;
    let intensity_factor = (session.target_tss.max(0.0) / hours / 100.0).sqrt().clamp(lo, hi);
    let target = tss_at(minutes, intensity_factor).min(session.target_tss);
    let g = build_workout(kind, minutes, session.intensity, target, rider, profile, session_seed(session), None, &[], session.format_id.as_deref());
    Some(PlannedSession {
        duration_min: minutes,
        target_tss: round1(g.tss).min(session.target_tss),
        asked_tss: Some(target),
        title: g.workout.name.clone(),
        format_id: Some(g.format_id),
        workout: Some(g.workout),
        eased_from: session.eased_from.clone().map(|e| {
            shorten(&undo_ease(session), minutes, rider, profile).map_or(e, |s| original(&s))
        }),
        ..session.clone()
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Restores what [`ease`] replaced (a session that wasn't eased comes back unchanged).
pub fn undo_ease(session: &PlannedSession) -> PlannedSession {
    let mut out = session.clone();
    if let Some(e) = out.eased_from.take() {
        if let Some(d) = e.duration_min {
            out.duration_min = d;
        }
        out.kind = e.kind;
        out.title = e.title;
        out.target_tss = e.target_tss;
        out.intensity = e.intensity;
        out.workout = e.workout;
        out.format_id = e.format_id;
    }
    out
}
