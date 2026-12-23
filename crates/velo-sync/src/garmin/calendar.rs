//! Planned sessions → Garmin calendar (pure): what to create, update, move or remove.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A Garmin workout BikeTo created for a session (stored as a `garminLink` record).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub session_id: String,
    pub workout_id: i64,
    /// `None` when scheduling failed after the workout was created.
    pub schedule_id: Option<i64>,
    /// `"YYYY-MM-DD"` it is scheduled on.
    pub date: String,
    /// [`super::content_hash`] of the body sent.
    pub hash: String,
}

/// A session that should be on the Garmin calendar.
#[derive(Debug, Clone, PartialEq)]
pub struct Desired {
    pub session_id: String,
    pub date: String,
    pub body: Value,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CalendarOp {
    /// Create the workout and schedule it, then store the link.
    Create { desired: Desired },
    /// PUT the new body (and unschedule/schedule if the date moved).
    Update { link: Link, desired: Desired },
    /// Same body, other date (or scheduling again after a failed one).
    Reschedule { link: Link, date: String },
    /// Unschedule and delete the workout, then tombstone the link.
    Remove { link: Link },
}

/// The ops that bring Garmin in line with `desired`: removes first, then updates and
/// reschedules, then creates. Links dated before `today` are left alone unless their
/// session is desired again. Dates are `"YYYY-MM-DD"` (they compare as strings).
pub fn reconcile(desired: &[Desired], links: &[Link], today: &str) -> Vec<CalendarOp> {
    let mut removes = vec![];
    let mut changes = vec![];
    let mut creates = vec![];
    for d in desired {
        match links.iter().find(|l| l.session_id == d.session_id) {
            None => creates.push(CalendarOp::Create { desired: d.clone() }),
            Some(l) if l.hash != d.hash => changes.push(CalendarOp::Update { link: l.clone(), desired: d.clone() }),
            Some(l) if l.date != d.date || l.schedule_id.is_none() => {
                changes.push(CalendarOp::Reschedule { link: l.clone(), date: d.date.clone() })
            }
            Some(_) => {}
        }
    }
    for l in links {
        if l.date.as_str() >= today && !desired.iter().any(|d| d.session_id == l.session_id) {
            removes.push(CalendarOp::Remove { link: l.clone() });
        }
    }
    removes.into_iter().chain(changes).chain(creates).collect()
}
