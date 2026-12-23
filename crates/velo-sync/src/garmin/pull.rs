//! What to do with Garmin's activities (pure).

use super::model::{family_of, RemoteActivity};
use velo_core::activity::{Activity, Sport};

/// Two activities starting this close are the same one.
pub const LINK_WINDOW_MS: i64 = 120_000;

#[derive(Debug, Clone, PartialEq)]
pub enum PullAction {
    /// Download the FIT and import it.
    Import(RemoteActivity),
    /// The local activity is that Garmin one: store its `garminId` (the local data wins).
    Link { activity_id: String, garmin_id: i64 },
    /// Fill the local activity's empty RPE with Garmin's.
    SetRpe { activity_id: String, rpe: u8 },
}

fn local_family(s: Sport) -> Sport {
    if s.is_cycling() { Sport::Cycling } else { s }
}

/// Overlap of two time spans as a share of the shorter one (0 when either is empty).
fn overlap_share(a_start: i64, a_s: u32, b_start: i64, b_s: u32) -> f64 {
    let (a_end, b_end) = (a_start + i64::from(a_s) * 1000, b_start + i64::from(b_s) * 1000);
    let shorter = i64::from(a_s.min(b_s)) * 1000;
    if shorter <= 0 {
        return 0.0;
    }
    let overlap = (a_end.min(b_end) - a_start.max(b_start)).max(0);
    overlap as f64 / shorter as f64
}

/// Whether a local activity and a Garmin one are the same session.
fn same(local: &Activity, remote: &RemoteActivity) -> bool {
    local_family(local.sport) == family_of(&remote.type_key)
        && ((local.start_time - remote.start_ms).abs() <= LINK_WINDOW_MS
            || overlap_share(local.start_time, local.duration_s, remote.start_ms, remote.duration_s) >= 0.5)
}

fn set_rpe(local: &Activity, remote: &RemoteActivity) -> Option<PullAction> {
    match (local.rpe, remote.rpe) {
        (None, Some(rpe)) if !local.deleted => Some(PullAction::SetRpe { activity_id: local.id.clone(), rpe }),
        _ => None,
    }
}

/// Plan the pull of `remote` against every local activity (tombstones included).
/// Actions come in `remote` order; a link is followed by its RPE fill.
pub fn plan_pull(local: &[Activity], remote: &[RemoteActivity]) -> Vec<PullAction> {
    // 1. Already known by garminId.
    let known: Vec<Option<&Activity>> =
        remote.iter().map(|r| local.iter().find(|a| a.garmin_id == Some(r.id))).collect();

    // 2. Links: every (remote, local) candidate pair, closest start first; each side
    //    used once.
    let mut pairs: Vec<(i64, usize, usize)> = vec![];
    for (ri, r) in remote.iter().enumerate() {
        if known[ri].is_some() {
            continue;
        }
        for (li, a) in local.iter().enumerate() {
            if !a.deleted && a.garmin_id.is_none() && same(a, r) {
                pairs.push(((a.start_time - r.start_ms).abs(), ri, li));
            }
        }
    }
    pairs.sort();
    let mut link_of: Vec<Option<usize>> = vec![None; remote.len()];
    let mut local_used = vec![false; local.len()];
    for (_, ri, li) in pairs {
        if link_of[ri].is_none() && !local_used[li] {
            link_of[ri] = Some(li);
            local_used[li] = true;
        }
    }

    let mut out = vec![];
    for (ri, r) in remote.iter().enumerate() {
        if let Some(a) = known[ri] {
            out.extend(set_rpe(a, r));
        } else if let Some(li) = link_of[ri] {
            let a = &local[li];
            out.push(PullAction::Link { activity_id: a.id.clone(), garmin_id: r.id });
            out.extend(set_rpe(a, r));
        } else if !r.manual {
            out.push(PullAction::Import(r.clone()));
        }
    }
    out
}
