//! The week screen's changes: try one, make it, take it back. The plan adapts to each.

use std::collections::BTreeMap;
use std::sync::Mutex;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use velo_core::analytics::Day;
use velo_core::plan::{self, Availability, DayOption, DaySlot, MoveDay, Plan, PlannedSession, SessionStatus, WINDOW_DAYS};

use crate::plan::{self as plans, AvailabilityWindow, DayAvailability, blocking};
use crate::storage::{self, Record};

type Result<T> = std::result::Result<T, String>;

/// A change the rider makes to the week.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WeekChange {
    /// "My time": the time of some of the next 7 days.
    Slots { days: Vec<DayAvailability> },
    /// "Less time": the session stays on its day, rebuilt; the day's time follows.
    Shorten { id: String, minutes: u32 },
    /// "Another day": the day it leaves becomes a day off.
    Move { id: String, date: Day },
    Skip { id: String },
    Ease { id: String },
}

/// A day whose rides a change altered.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedDay {
    pub date: Day,
    /// The rides it had before.
    pub was: Vec<PlannedSession>,
}

/// The next 7 days after a change, against before.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekPreview {
    pub window: AvailabilityWindow,
    pub changed: Vec<ChangedDay>,
    /// Planned TSS of the 7 days.
    pub tss_before: f64,
    pub tss_after: f64,
}

fn rest() -> DaySlot {
    DaySlot { ride: false, minutes: 0 }
}

fn in_window(date: Day, now_ms: i64, tz: i32) -> bool {
    (0..WINDOW_DAYS).contains(&date.since(Day::of_ms(now_ms, tz)))
}

fn make(conn: &Connection, change: &WeekChange, now_ms: i64, tz: i32) -> Result<()> {
    match change {
        WeekChange::Slots { days } => plans::store_slots(conn, days, now_ms, tz),
        WeekChange::Shorten { id, minutes } => {
            let s = plans::get_session(conn, id)?;
            if !in_window(s.date, now_ms, tz) {
                return Err("Only a session of the next 7 days can be shortened.".into());
            }
            let env = plans::env(conn)?;
            let short = plan::shorten(&s, *minutes, &env.rider, &env.profile).ok_or("This session can't be made that short.")?;
            storage::put(conn, &PlannedSession { pinned: true, auto_note: None, updated_at: plans::stamp(now_ms, s.updated_at), ..short })?;
            let slot = DaySlot { ride: true, minutes: *minutes };
            plans::store_slots(conn, &[DayAvailability { date: s.date, slot }], now_ms, tz)
        }
        WeekChange::Move { id, date } => {
            let from = plans::get_session(conn, id)?.date;
            plans::move_session(conn, id, *date, now_ms, tz)?;
            if from != *date && in_window(from, now_ms, tz) {
                plans::store_slots(conn, &[DayAvailability { date: from, slot: rest() }], now_ms, tz)?;
            }
            Ok(())
        }
        WeekChange::Skip { id } => plans::skip_session(conn, id, true, now_ms).map(|_| ()),
        WeekChange::Ease { id } => plans::ease_session(conn, id, false, now_ms).map(|_| ()),
    }?;
    plans::adapt_in(conn, now_ms, tz).map(|_| ())
}

fn rides(w: &AvailabilityWindow, k: usize) -> Vec<PlannedSession> {
    w.days[k].sessions.iter().map(|s| &s.session).filter(|s| !s.is_strength() && !s.skipped).cloned().collect()
}

fn tss(w: &AvailabilityWindow) -> f64 {
    (0..w.days.len()).flat_map(|k| rides(w, k)).map(|s| s.target_tss).sum()
}

/// What the rider sees of a session.
fn same_ride(a: &PlannedSession, b: &PlannedSession) -> bool {
    a.kind == b.kind && a.title == b.title && a.duration_min == b.duration_min && a.target_tss.round() == b.target_tss.round()
}

fn compare(before: &AvailabilityWindow, after: AvailabilityWindow) -> WeekPreview {
    let changed = (0..before.days.len())
        .filter_map(|k| {
            let (a, b) = (rides(before, k), rides(&after, k));
            let same = a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| same_ride(x, y));
            (!same).then(|| ChangedDay { date: before.days[k].date, was: a })
        })
        .collect();
    WeekPreview { changed, tss_before: tss(before), tss_after: tss(&after), window: after }
}

fn change_in(conn: &Connection, change: &WeekChange, now_ms: i64, tz: i32) -> Result<WeekPreview> {
    // Up to date first, so only what this change does is shown.
    plans::adapt_in(conn, now_ms, tz)?;
    let before = plans::availability_window_view(conn, now_ms, tz)?;
    make(conn, change, now_ms, tz)?;
    Ok(compare(&before, plans::availability_window_view(conn, now_ms, tz)?))
}

/// What `change` would do. Nothing is stored.
pub fn preview(conn: &mut Connection, change: &WeekChange, now_ms: i64, tz: i32) -> Result<WeekPreview> {
    storage::trial(conn, |c| change_in(c, change, now_ms, tz))
}

// ---------------------------------------------------------------------------
// Undo

/// One record a change wrote: what it was (`None`: it is new) and what it became.
type Touched<T> = (Option<T>, T);

#[derive(Debug, Default)]
pub struct Change {
    plans: Vec<Touched<Plan>>,
    sessions: Vec<Touched<PlannedSession>>,
    slots: Vec<Touched<Availability>>,
}

/// The last change, until the next one or until the app closes.
#[derive(Default)]
pub struct Undo(Mutex<Option<Change>>);

fn all<T: Record>(conn: &Connection) -> Result<BTreeMap<String, T>> {
    Ok(storage::list_all::<T>(conn)?.into_iter().map(|r| (r.id().into_owned(), r)).collect())
}

fn touched<T: Record + PartialEq>(mut before: BTreeMap<String, T>, conn: &Connection) -> Result<Vec<Touched<T>>> {
    Ok(all::<T>(conn)?
        .into_iter()
        .filter_map(|(id, now)| match before.remove(&id) {
            Some(b) if b == now => None,
            b => Some((b, now)),
        })
        .collect())
}

/// Make `change`; returns the week and what Undo needs.
pub fn apply(conn: &mut Connection, change: &WeekChange, now_ms: i64, tz: i32) -> Result<(WeekPreview, Change)> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let (p, s, a) = (all::<Plan>(&tx)?, all::<PlannedSession>(&tx)?, all::<Availability>(&tx)?);
    let out = change_in(&tx, change, now_ms, tz)?;
    let undo = Change { plans: touched(p, &tx)?, sessions: touched(s, &tx)?, slots: touched(a, &tx)? };
    tx.commit().map_err(|e| e.to_string())?;
    Ok((out, undo))
}

/// Put `records` back as they were, unless one changed since. `with` sets the time, and
/// deletes a record the change had made.
fn restore<T: Record + PartialEq>(conn: &Connection, records: Vec<Touched<T>>, now_ms: i64, with: impl Fn(T, i64, bool) -> T) -> Result<()> {
    for (before, after) in records {
        if storage::get::<T>(conn, &after.id())?.as_ref() != Some(&after) {
            return Err("The plan has changed since, so this can't be undone.".into());
        }
        let at = plans::stamp(now_ms, after.updated_at());
        let back = match before {
            Some(b) => {
                let deleted = b.deleted();
                with(b, at, deleted)
            }
            None => with(after, at, true),
        };
        storage::put(conn, &back)?;
    }
    Ok(())
}

/// Bring back the week as it was before `change`.
pub fn undo(conn: &mut Connection, change: Change, now_ms: i64) -> Result<()> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    restore(&tx, change.plans, now_ms, |r, updated_at, deleted| Plan { updated_at, deleted, ..r })?;
    restore(&tx, change.sessions, now_ms, |r, updated_at, deleted| PlannedSession { updated_at, deleted, ..r })?;
    restore(&tx, change.slots, now_ms, |r, updated_at, deleted| Availability { updated_at, deleted, ..r })?;
    tx.commit().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Another day

/// The days a session can move to: the next 7, or the 7 around a later session.
pub fn days_for(conn: &Connection, id: &str, now_ms: i64, tz: i32) -> Result<Vec<DayOption>> {
    let s = plans::get_session(conn, id)?;
    let today = Day::of_ms(now_ms, tz);
    let from = if in_window(s.date, now_ms, tz) { today } else { today.max(s.date.shift(-3)) };
    // A day more on each side, for the hard sessions next to the week.
    let c = plans::calendar(conn, from.shift(-1), from.shift(WINDOW_DAYS), now_ms, tz)?;
    let ridden = |d: Day| {
        c.sessions.iter().zip(&c.states).any(|(x, st)| x.date == d && !x.is_strength() && st.status == SessionStatus::Done)
    };
    let days: Vec<MoveDay> = c
        .days
        .iter()
        .map(|d| MoveDay {
            date: d.date,
            slot: d.slot.unwrap_or_default(),
            rides: c.sessions.iter().filter(|x| x.date == d.date && !x.is_strength() && !x.skipped).cloned().collect(),
            ridden: ridden(d.date) || d.date < from || d.date == from.shift(WINDOW_DAYS),
        })
        .collect();
    Ok(plan::day_options(&s, &days))
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn week_preview(app: AppHandle, change: WeekChange, tz_offset_min: i32) -> Result<WeekPreview> {
    blocking(app, move |db| preview(&mut db.conn(), &change, storage::now_ms(), tz_offset_min)).await
}

#[tauri::command]
pub async fn week_apply(app: AppHandle, change: WeekChange, tz_offset_min: i32) -> Result<WeekPreview> {
    let keep = app.clone();
    blocking(app, move |db| {
        let (out, undo) = apply(&mut db.conn(), &change, storage::now_ms(), tz_offset_min)?;
        *keep.state::<Undo>().0.lock().unwrap_or_else(|e| e.into_inner()) = Some(undo);
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn week_undo(app: AppHandle) -> Result<()> {
    let handle = app.clone();
    blocking(app, move |db| {
        let last = handle.state::<Undo>();
        let change = last.0.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("There is nothing to undo.")?;
        undo(&mut db.conn(), change, storage::now_ms())
    })
    .await
}

#[tauri::command]
pub async fn session_days(app: AppHandle, id: String, tz_offset_min: i32) -> Result<Vec<DayOption>> {
    blocking(app, move |db| days_for(&db.conn(), &id, storage::now_ms(), tz_offset_min)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{NOW, TZ, plan_request};

    /// A 6-week plan that started two weeks ago, up to date.
    fn db() -> Connection {
        let mut c = storage::open_in_memory().unwrap();
        storage::save_rider_settings(&c, 250.0, 70.0, 1).unwrap();
        let today = Day::of_ms(NOW, TZ);
        plans::create(&mut c, plan_request(today.shift(-14), 6), NOW - 14 * 86_400_000, TZ).unwrap();
        plans::adapt(&mut c, NOW, TZ).unwrap();
        c
    }

    fn window(c: &Connection) -> AvailabilityWindow {
        plans::availability_window_view(c, NOW, TZ).unwrap()
    }

    /// The first generated ride of the window after today, long enough to shorten.
    fn ride(c: &Connection) -> PlannedSession {
        let w = window(c);
        (1..7).flat_map(|k| rides(&w, k)).find(|s| plan::can_shorten(s) && s.duration_min >= 45).unwrap()
    }

    fn off(date: Day) -> WeekChange {
        WeekChange::Slots { days: vec![DayAvailability { date, slot: rest() }] }
    }

    #[test]
    fn a_preview_shows_what_applying_does_and_stores_nothing() {
        let mut c = db();
        let s = ride(&c);
        for change in [
            off(s.date),
            WeekChange::Shorten { id: s.id.clone(), minutes: 30 },
            WeekChange::Move { id: s.id.clone(), date: s.date.shift(1) },
            WeekChange::Skip { id: s.id.clone() },
        ] {
            let (raw, count) = (storage::list_raw(&c).unwrap(), storage::change_count());
            let seen = preview(&mut c, &change, NOW, TZ).unwrap();
            assert_eq!(storage::list_raw(&c).unwrap(), raw, "{change:?}");
            assert_eq!(storage::change_count(), count, "no sync for a preview");
            assert!(seen.changed.iter().any(|d| d.date == s.date), "{change:?}");
            let before = window(&c);
            let (done, u) = apply(&mut c, &change, NOW, TZ).unwrap();
            assert_eq!(done, seen, "{change:?}");
            // Undo: the same week as before, and the plan leaves it so.
            undo(&mut c, u, NOW + 1).unwrap();
            assert_eq!(compare(&before, window(&c)).changed, [], "{change:?}");
            plans::adapt(&mut c, NOW + 2, TZ).unwrap();
            assert_eq!(compare(&before, window(&c)).changed, [], "{change:?}");
        }
    }

    #[test]
    fn less_time_keeps_the_session_on_its_day_and_sets_the_time() {
        let mut c = db();
        let s = ride(&c);
        apply(&mut c, &WeekChange::Shorten { id: s.id.clone(), minutes: 30 }, NOW, TZ).unwrap();
        let after = plans::get_session(&c, &s.id).unwrap();
        assert_eq!((after.date, after.kind, after.duration_min, after.pinned), (s.date, s.kind, 30, true));
        let w = window(&c);
        let day = w.days.iter().find(|d| d.date == s.date).unwrap();
        assert_eq!((day.slot.min(), day.overridden), (30, true));
    }

    #[test]
    fn another_day_leaves_a_day_off() {
        let mut c = db();
        let s = ride(&c);
        let to = days_for(&c, &s.id, NOW, TZ).unwrap().into_iter().find(|o| o.date > s.date).unwrap().date;
        apply(&mut c, &WeekChange::Move { id: s.id.clone(), date: to }, NOW, TZ).unwrap();
        assert_eq!(plans::get_session(&c, &s.id).unwrap().date, to);
        let w = window(&c);
        let k = w.days.iter().position(|d| d.date == s.date).unwrap();
        assert!(rides(&w, k).is_empty() && !w.days[k].slot.is_ride());
    }

    #[test]
    fn undo_refuses_when_something_changed_since() {
        let mut c = db();
        let s = ride(&c);
        let (_, u) = apply(&mut c, &WeekChange::Skip { id: s.id.clone() }, NOW, TZ).unwrap();
        plans::skip_session(&c, &s.id, false, NOW + 5).unwrap();
        let raw = storage::list_raw(&c).unwrap();
        assert!(undo(&mut c, u, NOW + 6).is_err());
        assert_eq!(storage::list_raw(&c).unwrap(), raw, "nothing half undone");
    }
}
