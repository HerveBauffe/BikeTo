//! Training plan commands (D-34, D-35).
//!
//! The plan is automatic: [`adapt`] lays out everything from today on again after each
//! change (commands here, a Garmin sync, the screens when they open).
//!
//! All plan math lives in `velo_core::plan`; this module loads and saves the `plan` and
//! `session` records (generic `records` table, D-25), assembles what the screens show
//! and calls velo-core. Every function below the commands takes a `&Connection` and the
//! clock / UTC offset as arguments, so it is tested on an in-memory database.
//!
//! - `plan/{id}`: `sort_key` = `createdAt`. At most one live plan (D-48: deleted, never
//!   archived); if a sync ever brings two, the newest `createdAt` is the active one (and
//!   `sync` deletes the others).
//! - `session/{id}`: `sort_key` = the session's day (`Day.0`, days since 1970-01-01), so a
//!   date range is one indexed query ([`storage::list_range`]).
//! - Writes stamp `updatedAt = max(now, previous + 1)`, so an edit always wins (D-09).

use crate::settings::{self, TrainingSettings};
use crate::storage::{self, Db, Record};
use rusqlite::Connection;
use std::collections::BTreeMap;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use velo_core::activity::{Activity, Sport};
use velo_core::analytics::{self as an, Dashboard, Day, Fitness, Goals, daily_loads, fitness_series};
use velo_core::generator::{RiderProfile, WorkoutKind};
use velo_core::strength::{self, DoneStrength, Feedback, StrengthInput};
use velo_core::plan::{
    self, Availability, CurrentLoad, DaySlot, GenInput, GoalFocus, GroupFeel, Phase, Plan, PlanDraft, PlanEvent, PlanLength, PlanRequest,
    PlanStyle, PlanWeek, PlannedSession, Replan, ReplanInput, Role, SessionKind,
    SessionState, SessionStatus, Signal, SignalInput,
};
use velo_core::profile::TrainingProfile;
use velo_core::workout::{self, Workout};

pub type Result<T> = std::result::Result<T, String>;

/// Days of training that make the "current" load (plan wizard, generator start).
pub const CURRENT_DAYS: i32 = 28;
/// Longest fitness projection (Dashboard): 6 weeks.
pub const PROJECTION_DAYS: i32 = 42;
/// Longest `calendar_range` span (days).
pub const MAX_RANGE_DAYS: i32 = 400;
/// "Next session" shown on a rest day looks this far ahead.
const NEXT_DAYS: i32 = 90;

impl Record for Plan {
    const KIND: &'static str = "plan";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        self.created_at
    }
}

impl Record for PlannedSession {
    const KIND: &'static str = "session";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.id.as_str().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        i64::from(self.date.0)
    }
}

/// `availability/{YYYY-MM-DD}` (D-37): the id is the date, `sort_key` its day number.
impl Record for Availability {
    const KIND: &'static str = "availability";
    fn id(&self) -> std::borrow::Cow<'_, str> {
        self.date.to_string().into()
    }
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
    fn sort_key(&self) -> i64 {
        i64::from(self.date.0)
    }
}

/// A newer `updatedAt` than the stored one, so the write always wins (D-09).
pub(crate) fn stamp(now_ms: i64, prev: i64) -> i64 {
    now_ms.max(prev + 1)
}

fn new_id() -> String {
    ulid::Ulid::generate().to_string()
}

// ---------------------------------------------------------------------------
// Loading

/// Rider and training profile for the generator (default profile when none is stored).
pub struct Env {
    pub rider: RiderProfile,
    pub profile: TrainingProfile,
}

pub fn env(conn: &Connection) -> Result<Env> {
    let rider = storage::rider_settings(conn)?;
    let training = settings::training(conn)?;
    let rider = crate::editor::rider_profile(
        rider.map(|r| r.ftp_w),
        rider.map(|r| r.weight_kg),
        training.as_ref().map(|t| &t.profile),
    );
    let profile = training.as_ref().map(|t| t.profile.clone()).unwrap_or_default();
    Ok(Env { rider, profile })
}

/// The active plan: the live plan (the newest `createdAt` if a sync brought two).
pub fn active_plan(conn: &Connection) -> Result<Option<Plan>> {
    Ok(storage::list::<Plan>(conn)?.into_iter().max_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id))))
}

pub fn get_plan(conn: &Connection, id: &str) -> Result<Plan> {
    storage::get::<Plan>(conn, id)?.filter(|p| !p.deleted).ok_or_else(|| "Plan not found".into())
}

pub fn get_session(conn: &Connection, id: &str) -> Result<PlannedSession> {
    storage::get::<PlannedSession>(conn, id)?
        .filter(|s| !s.deleted)
        .ok_or_else(|| "Session not found".into())
}

/// Live sessions dated `from..=to`, by date.
pub fn sessions_between(conn: &Connection, from: Day, to: Day) -> Result<Vec<PlannedSession>> {
    storage::list_range(conn, i64::from(from.0), i64::from(to.0))
}

/// Live availability overrides dated `from..=to`, by date.
pub fn overrides_between(conn: &Connection, from: Day, to: Day) -> Result<Vec<Availability>> {
    storage::list_range(conn, i64::from(from.0), i64::from(to.0))
}

/// Live activities whose local day is in `from..=to`.
fn activities_between(acts: &[Activity], tz: i32, from: Day, to: Day) -> Vec<Activity> {
    acts.iter()
        .filter(|a| {
            let d = Day::of_ms(a.start_time, tz);
            !a.deleted && d >= from && d <= to
        })
        .cloned()
        .collect()
}

/// First and last day of a plan (Monday of week 1 .. Sunday of the last week).
fn plan_span(p: &Plan) -> Option<(Day, Day)> {
    Some((p.weeks.first()?.start, p.weeks.last()?.start.shift(6)))
}

fn is_cycling(a: &Activity) -> bool {
    a.sport.is_cycling()
}

/// What the plan reckons load from: its projection has no strength in it, so counting the
/// strength done would read as tired (D-63). The charts do count it.
fn without_strength(acts: &[Activity]) -> Vec<Activity> {
    acts.iter().filter(|a| a.sport != Sport::Strength).cloned().collect()
}

/// Load of the last [`CURRENT_DAYS`] days through today: weekly TSS and hours = the
/// cycling rides' load and moving time / 4 (`None` without a ride in the window); CTL
/// and ATL from every activity (as the Dashboard), 0 without any.
pub fn current_load(acts: &[Activity], tz: i32, today: Day) -> CurrentLoad {
    let acts = &without_strength(acts);
    let from = today.shift(1 - CURRENT_DAYS);
    let recent: Vec<&Activity> = acts
        .iter()
        .filter(|a| !a.deleted && is_cycling(a))
        .filter(|a| {
            let d = Day::of_ms(a.start_time, tz);
            d >= from && d <= today
        })
        .collect();
    let weeks = f64::from(CURRENT_DAYS) / 7.0;
    let (weekly_tss, weekly_hours) = if recent.is_empty() {
        (None, None)
    } else {
        let tss: f64 = recent.iter().filter_map(|a| a.load()).sum();
        let hours: f64 = recent.iter().map(|a| f64::from(a.moving_s) / 3600.0).sum();
        (Some(tss / weeks), Some(hours / weeks))
    };
    let first = acts.iter().filter(|a| !a.deleted).map(|a| Day::of_ms(a.start_time, tz)).filter(|d| *d <= today).min();
    let (ctl, atl) = first.map_or((0.0, 0.0), |f| {
        fitness_series(&daily_loads(acts, tz, f, today), 0.0, 0.0).last().map_or((0.0, 0.0), |x| (x.ctl, x.atl))
    });
    CurrentLoad { ctl, atl, weekly_tss, weekly_hours, best_weekly_tss: best_year(acts, tz, today) }
}

/// [`plan::best_weekly_tss`] over the last 52 full weeks before `today`'s.
fn best_year(acts: &[Activity], tz: i32, today: Day) -> Option<f64> {
    let first = today.week_start().shift(-52 * 7);
    let mut weeks = [0.0; 52];
    for a in acts.iter().filter(|a| !a.deleted && is_cycling(a)) {
        let k = Day::of_ms(a.start_time, tz).since(first).div_euclid(7);
        if let Some(w) = usize::try_from(k).ok().and_then(|k| weeks.get_mut(k)) {
            *w += a.load().unwrap_or(0.0);
        }
    }
    plan::best_weekly_tss(&weeks)
}

// ---------------------------------------------------------------------------
// DTOs

/// `plan_context`: what the wizard starts from.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanContext {
    pub profile: Option<TrainingSettings>,
    pub current_weekly_hours: Option<f64>,
    pub current_weekly_tss: Option<f64>,
    pub ctl: f64,
    pub active_plan: Option<Plan>,
}

/// A done activity as the calendar shows it.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityBrief {
    pub id: String,
    pub start_time: i64,
    pub day: Day,
    pub name: String,
    pub sport: Sport,
    /// `Activity::load` (TSS, else hrTSS), `null` without one.
    pub load: Option<f64>,
    pub moving_s: u32,
    pub session_id: Option<String>,
}

impl ActivityBrief {
    fn of(a: &Activity, tz: i32) -> Self {
        ActivityBrief {
            id: a.id.clone(),
            start_time: a.start_time,
            day: Day::of_ms(a.start_time, tz),
            name: a.name.clone(),
            sport: a.sport,
            load: a.load(),
            moving_s: a.moving_s,
            session_id: a.session_id.clone(),
        }
    }
}

/// `calendar_range`.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    /// Live sessions dated in the range (the plan's and manual ones), by date.
    pub sessions: Vec<PlannedSession>,
    /// One per session, same order.
    pub states: Vec<SessionState>,
    /// Activities started in the range (local days), oldest first.
    pub activities: Vec<ActivityBrief>,
    /// The active plan's weeks overlapping the range.
    pub weeks: Vec<PlanWeek>,
    pub plan: Option<Plan>,
    /// One per day of the range: the slot in force (D-37).
    pub days: Vec<CalendarDay>,
}

/// A day's slot in force (`calendar_range`, D-37).
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDay {
    pub date: Day,
    /// The availability override, else the active plan's grid on that date (within the
    /// plan's weeks); `null` outside the plan without an override.
    pub slot: Option<DaySlot>,
    /// An availability override is in force.
    pub overridden: bool,
}

/// A session with its state (`availability_window`).
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWithState {
    #[serde(flatten)]
    pub session: PlannedSession,
    pub state: SessionState,
}

/// One day of the "Plan my week" window.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowDay {
    pub date: Day,
    /// The slot in force: the override, else the plan's grid (rest without a plan).
    pub slot: DaySlot,
    /// The plan's grid on that date (`null` without an active plan covering it).
    pub usual: Option<DaySlot>,
    pub overridden: bool,
    /// Live sessions dated that day (any plan, manual ones), with their states.
    pub sessions: Vec<SessionWithState>,
}

/// `availability_window`.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilityWindow {
    pub today: Day,
    /// Today .. today + 6.
    pub days: Vec<WindowDay>,
    /// The active plan's weeks touching the window.
    pub weeks: Vec<PlanWeek>,
    pub has_plan: bool,
}

/// One day of `availability_set`.
#[derive(Clone, Copy, PartialEq, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayAvailability {
    pub date: Day,
    pub slot: DaySlot,
}

/// One of today's sessions.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodaySession {
    #[serde(flatten)]
    pub session: PlannedSession,
    pub state: SessionState,
    /// Signals that suggest "Ease" (only on a planned, not done, not eased, non-recovery session).
    pub signals: Vec<Signal>,
}

/// `today`.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Today {
    pub date: Day,
    pub sessions: Vec<TodaySession>,
    /// The active plan's week containing today.
    pub week: Option<PlanWeek>,
    /// The next live, not-skipped session after today (within 90 days), for a rest day.
    pub next: Option<PlannedSession>,
    /// An active plan exists (else Home offers "Create a training plan").
    pub has_plan: bool,
    /// Today's rides (cycling family) no session matched, by start time: "Count this ride".
    pub unmatched_rides: Vec<ActivityBrief>,
}

/// `plan_rest_policy`: minimum rest days per week and longest run of riding days.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestPolicy {
    pub min_rest: u32,
    pub max_streak: u32,
}

/// A remaining plan week before and after a change of the usual week.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegridWeek {
    pub index: u32,
    pub start: Day,
    pub phase: Phase,
    pub before_tss: f64,
    pub before_min: u32,
    pub after_tss: f64,
    pub after_min: u32,
}

/// Planned TSS of one Dashboard week.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedWeekTss {
    pub start: Day,
    pub tss: f64,
}

/// `activity_ftp_estimate`.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpEstimate {
    /// Best 60 s power of the ride (W).
    pub best60_w: f64,
    /// `plan::ramp_ftp(best60W)` = 0.75 × best minute, rounded.
    pub ftp_w: f64,
}

// ---------------------------------------------------------------------------
// Logic (testable without Tauri)

/// The workout kind a library category reads as, for Easier (`None` = an FTP test: Easier
/// makes an endurance ride of it, or a recovery ride when that would not be easier).
pub fn category_kind(c: crate::library::Category) -> Option<WorkoutKind> {
    use crate::library::Category as C;
    Some(match c {
        C::Recovery => WorkoutKind::Recovery,
        C::Endurance => WorkoutKind::Endurance,
        C::Tempo => WorkoutKind::Tempo,
        C::SweetSpot => WorkoutKind::SweetSpot,
        C::Threshold => WorkoutKind::Threshold,
        C::Vo2max => WorkoutKind::Vo2max,
        C::Anaerobic => WorkoutKind::Anaerobic,
        C::Mixed => WorkoutKind::Mixed,
        C::FtpTest => return None,
    })
}

/// The kind Easier steps down from: a library session's workout category (when the
/// workout still exists), else `plan::ease_base`.
fn ease_base(conn: &Connection, s: &PlannedSession) -> Option<WorkoutKind> {
    if let SessionKind::Library { workout_id } = &s.kind
        && let Ok(w) = crate::library::get_live(conn, workout_id)
    {
        return category_kind(w.category());
    }
    plan::ease_base(s)
}

/// The library workouts of the `library` sessions among `sessions`, by id, for matching
/// rides to sessions. One that no longer exists is left out.
pub fn library_workouts(conn: &Connection, sessions: &[PlannedSession]) -> BTreeMap<String, Workout> {
    let mut out = BTreeMap::new();
    for s in sessions {
        if let SessionKind::Library { workout_id } = &s.kind
            && !out.contains_key(workout_id)
            && let Ok(w) = crate::library::get_live(conn, workout_id)
        {
            out.insert(workout_id.clone(), w.workout);
        }
    }
    out
}

/// `plan::session_states` sets `canEase` without the library; redo it for library sessions.
fn fill_can_ease(conn: &Connection, sessions: &[PlannedSession], states: &mut [SessionState]) {
    for (s, st) in sessions.iter().zip(states.iter_mut()) {
        if matches!(s.kind, SessionKind::Library { .. }) {
            st.can_ease = plan::can_ease(s, ease_base(conn, s), st.status == SessionStatus::Done);
        }
    }
}

/// Moves and new sessions never go before today.
fn not_past(date: Day, today: Day) -> Result<()> {
    if date < today {
        return Err("Sessions can't be moved or added to a day in the past.".into());
    }
    Ok(())
}

pub fn context(conn: &Connection, now_ms: i64, tz: i32) -> Result<PlanContext> {
    let acts = storage::list::<Activity>(conn)?;
    let cur = current_load(&acts, tz, Day::of_ms(now_ms, tz));
    Ok(PlanContext {
        profile: settings::training(conn)?,
        current_weekly_hours: cur.weekly_hours,
        current_weekly_tss: cur.weekly_tss,
        ctl: cur.ctl,
        active_plan: active_plan(conn)?,
    })
}

fn gen_input(conn: &Connection, request: PlanRequest, now_ms: i64, tz: i32, with_workouts: bool) -> Result<GenInput> {
    let Env { rider, profile, .. } = env(conn)?;
    let acts = storage::list::<Activity>(conn)?;
    let current = current_load(&acts, tz, Day::of_ms(now_ms, tz));
    let recent_zones = plan::recent_zones(&acts, tz, Day::of_ms(now_ms, tz));
    Ok(GenInput { request, profile, rider, current, with_workouts, recent_zones })
}

pub fn preview(conn: &Connection, request: PlanRequest, now_ms: i64, tz: i32) -> Result<PlanDraft> {
    plan::generate(&gen_input(conn, request, now_ms, tz, false)?).map_err(|e| e.to_string())
}

/// Tombstone plan `p` and all its sessions, done ones included (activities stay, D-48).
/// Done strength sessions stay: the rider's progress is read from them (D-63).
/// Returns how many sessions were deleted.
fn delete_in(conn: &Connection, p: Plan, now_ms: i64) -> Result<usize> {
    let mut n = 0;
    let tz = crate::wear::tz(None);
    let (strength, states) = strength_sessions(conn, &storage::list::<Activity>(conn)?, Day::of_ms(now_ms, tz), tz)?;
    let kept = |s: &PlannedSession| strength.iter().zip(&states).any(|(x, st)| x.id == s.id && st.status == SessionStatus::Done);
    for s in storage::list::<PlannedSession>(conn)?.into_iter().filter(|s| s.plan_id.as_deref() == Some(p.id.as_str()) && !kept(s)) {
        let s = PlannedSession { deleted: true, updated_at: stamp(now_ms, s.updated_at), ..s };
        storage::put(conn, &s)?;
        n += 1;
    }
    storage::put(conn, &Plan { deleted: true, updated_at: stamp(now_ms, p.updated_at), ..p })?;
    Ok(n)
}

/// Generate with workouts and store the plan and its sessions (ULIDs). A plan that
/// already exists is deleted with all its sessions (D-48: the UI asks first). All in one
/// transaction.
pub fn create(conn: &mut Connection, request: PlanRequest, now_ms: i64, tz: i32) -> Result<Plan> {
    let draft = plan::generate(&gen_input(conn, request.clone(), now_ms, tz, true)?).map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for old in storage::list::<Plan>(&tx)? {
        delete_in(&tx, old, now_ms)?;
    }
    let p = Plan {
        id: new_id(),
        updated_at: now_ms,
        deleted: false,
        created_at: now_ms,
        name: draft.name,
        request,
        weeks: draft.weeks,
        grid_changes: Vec::new(),
        anchor: None,
    };
    storage::put(&tx, &p)?;
    for s in draft.sessions {
        let s = PlannedSession { id: new_id(), updated_at: now_ms, plan_id: Some(p.id.clone()), ..s };
        storage::put(&tx, &s)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(p)
}

/// [`plan::replan`] of plan `p` (stored, or with a change to try) on the stored state.
fn replan_in(conn: &Connection, p: &Plan, now_ms: i64, tz: i32, with_workouts: bool) -> Result<Replan> {
    let today = Day::of_ms(now_ms, tz);
    let first = p.request.start.week_start();
    let last = plan_span(p).map_or(first, |s| s.1).max(plan::last_day(p));
    let sessions = sessions_between(conn, first, last)?;
    let all = storage::list::<Activity>(conn)?;
    let acts = paired_activities(&sessions, &all, first, last, tz);
    let overrides = overrides_between(conn, first, last)?;
    let library = library_workouts(conn, &sessions);
    let form = an::dashboard(&without_strength(&all), &Goals::default(), tz, today, 1);
    let fatigue = plan::fatigue(&SignalInput {
        form: form.form,
        monotony: form.monotony,
        activities: &all,
        sessions: &[],
        library: &library,
        tz_offset_min: tz,
        today,
    });
    let Env { rider, profile } = env(conn)?;
    let (tired, wants_strength, gear) = (fatigue.is_some(), profile.strength, profile.gear());
    let mut r = plan::replan(&ReplanInput {
        plan: p,
        sessions: &sessions,
        activities: &acts,
        library: &library,
        overrides: &overrides,
        tz_offset_min: tz,
        today,
        profile,
        rider,
        current: current_load(&all, tz, p.request.start.shift(-1)),
        fitness: form.fitness.last().copied().filter(|f| f.date == today),
        fatigue,
        recent_zones: plan::recent_zones(&all, tz, today),
        with_workouts,
    })
    .map_err(|e| e.to_string())?;
    if with_workouts {
        let mut rides: Vec<PlannedSession> = sessions
            .into_iter()
            .filter(|s| !r.remove.contains(&s.id) && !r.write.iter().any(|w| w.id == s.id))
            .collect();
        rides.extend(r.write.iter().cloned());
        let states = plan::session_states(&rides, &acts, &library, tz, today);
        let days = strength::ride_days(&r.plan, &rides, &states, &acts, tz);
        let (sessions, states) = strength_sessions(conn, &all, today, tz)?;
        let s = strength::lay_out(&StrengthInput {
            plan: &r.plan,
            days: &days,
            sessions: &sessions,
            states: &states,
            levels: &strength::levels(&done_strength(&sessions, &states, &all, tz), today, &gear),
            gear: &gear,
            today,
            tired,
            enabled: wants_strength,
        });
        r.write.extend(s.write);
        r.remove.extend(s.remove);
    }
    Ok(r)
}

/// Every live strength session, those of earlier plans included, with its state (D-63).
fn strength_sessions(conn: &Connection, all: &[Activity], today: Day, tz: i32) -> Result<(Vec<PlannedSession>, Vec<SessionState>)> {
    let sessions: Vec<PlannedSession> = storage::list::<PlannedSession>(conn)?.into_iter().filter(|s| s.is_strength()).collect();
    let acts: Vec<Activity> = all.iter().filter(|a| a.sport == Sport::Strength).cloned().collect();
    let states = plan::session_states(&sessions, &acts, &BTreeMap::new(), tz, today);
    Ok((sessions, states))
}

/// The done ones, on the day they were done: what the levels are replayed from.
fn done_strength(sessions: &[PlannedSession], states: &[SessionState], all: &[Activity], tz: i32) -> Vec<DoneStrength> {
    let mut out: Vec<(i64, DoneStrength)> = sessions
        .iter()
        .zip(states)
        .filter_map(|(s, st)| {
            let SessionKind::Strength { session, exercises } = &s.kind else { return None };
            let a = all.iter().find(|a| Some(&a.id) == st.activity_id.as_ref())?;
            let done = DoneStrength {
                date: Day::of_ms(a.start_time, tz),
                legs: session.is_legs(),
                exercises: exercises.clone(),
                feedback: s.feedback,
                rpe: a.rpe,
            };
            Some((a.start_time, done))
        })
        .collect();
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, d)| d).collect()
}

/// Where the rider stands on every strength movement, with the equipment in the profile.
fn strength_now(conn: &Connection, now_ms: i64, tz: i32) -> Result<Vec<strength::Movement>> {
    let today = Day::of_ms(now_ms, tz);
    let gear = env(conn)?.profile.gear();
    let all = storage::list::<Activity>(conn)?;
    let (sessions, states) = strength_sessions(conn, &all, today, tz)?;
    let block = active_plan(conn)?.map_or(0, |p| strength::block(&p, today));
    Ok(strength::overview(&strength::levels(&done_strength(&sessions, &states, &all, tz), today, &gear), &gear, block))
}

#[tauri::command]
pub async fn strength_overview(app: AppHandle, tz_offset_min: i32) -> Result<Vec<strength::Movement>> {
    blocking(app, move |db| strength_now(&db.conn(), storage::now_ms(), tz_offset_min)).await
}

/// Store a [`Replan`]; returns whether anything changed. `updatedAt` grows by 1 only, so
/// the rider's own edits on another device win the next sync (D-09).
fn store_replan(conn: &Connection, r: Replan) -> Result<bool> {
    let mut changed = false;
    let stored = get_plan(conn, &r.plan.id)?;
    if r.plan != stored {
        storage::put(conn, &Plan { updated_at: stored.updated_at + 1, ..r.plan })?;
        changed = true;
    }
    for s in r.write {
        // A deleted session of the same day comes back.
        let prev = storage::get::<PlannedSession>(conn, &s.id)?.map_or(0, |o| o.updated_at);
        storage::put(conn, &PlannedSession { updated_at: s.updated_at.max(prev + 1), ..s })?;
        changed = true;
    }
    for id in r.remove {
        if let Some(s) = storage::get::<PlannedSession>(conn, &id)?.filter(|s| !s.deleted) {
            storage::put(conn, &PlannedSession { deleted: true, updated_at: s.updated_at + 1, ..s })?;
            changed = true;
        }
    }
    Ok(changed)
}

/// The automatic plan (D-34): the active plan from today on, laid out again around the
/// rides, the time available and the sessions the rider fixed. Cheap and without effect
/// when nothing changed. Returns whether something did.
pub fn adapt(conn: &mut Connection, now_ms: i64, tz: i32) -> Result<bool> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let changed = adapt_in(&tx, now_ms, tz)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(changed)
}

/// [`adapt`] inside the caller's transaction.
pub fn adapt_in(conn: &Connection, now_ms: i64, tz: i32) -> Result<bool> {
    let Some(p) = active_plan(conn)? else { return Ok(false) };
    store_replan(conn, replan_in(conn, &p, now_ms, tz, true)?)
}

/// [`adapt`] after a change that is already stored: a failure is only logged.
fn adapt_after(conn: &mut Connection, now_ms: i64, tz: i32) {
    if let Err(e) = adapt(conn, now_ms, tz) {
        log::warn!("the plan could not be adapted: {e}");
    }
}

/// The active plan `id`, for a change to it.
fn changeable_plan(conn: &Connection, id: &str) -> Result<Plan> {
    let p = get_plan(conn, id)?;
    if active_plan(conn)?.is_none_or(|a| a.id != p.id) {
        return Err("Only the active plan can be changed.".into());
    }
    Ok(p)
}

/// The plan with a new usual week from `from` on (today .. the plan's last day).
fn regridded(p: &Plan, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day, today: Day) -> Result<Plan> {
    if from < today || from > plan::last_day(p) {
        return Err("The new week must start between today and the plan's last day.".into());
    }
    Ok(plan::with_grid(p, grid, rest_days, from))
}

/// What a new usual week from `from` on would do to the weeks left (no workouts, fast).
pub fn regrid_preview(conn: &Connection, id: &str, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day, now_ms: i64, tz: i32) -> Result<Vec<RegridWeek>> {
    let p = changeable_plan(conn, id)?;
    let new = regridded(&p, grid, rest_days, from, Day::of_ms(now_ms, tz))?;
    let after = replan_in(conn, &new, now_ms, tz, false)?.plan;
    Ok(after
        .weeks
        .iter()
        .filter(|w| w.start.shift(6) >= from)
        .map(|w| {
            let b = p.week_of(w.start);
            RegridWeek {
                index: w.index,
                start: w.start,
                phase: w.phase,
                before_tss: b.map_or(0.0, |b| b.target_tss),
                before_min: b.map_or(0, |b| b.target_min),
                after_tss: w.target_tss,
                after_min: w.target_min,
            }
        })
        .collect())
}

/// Store a changed plan and lay it out again, or neither.
fn change_plan(conn: &mut Connection, p: Plan, now_ms: i64, tz: i32) -> Result<Plan> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = p.id.clone();
    storage::put(&tx, &Plan { updated_at: stamp(now_ms, p.updated_at), ..p })?;
    let stored = get_plan(&tx, &id)?;
    store_replan(&tx, replan_in(&tx, &stored, now_ms, tz, true)?)?;
    let out = get_plan(&tx, &id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Apply a new usual week from `from` on.
pub fn regrid_apply(conn: &mut Connection, id: &str, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day, now_ms: i64, tz: i32) -> Result<Plan> {
    let p = changeable_plan(conn, id)?;
    let p = regridded(&p, grid, rest_days, from, Day::of_ms(now_ms, tz))?;
    change_plan(conn, p, now_ms, tz)
}

/// Change the races of a plan (D-61): it then runs to the last one. Without any left it
/// keeps its length.
pub fn set_events(conn: &mut Connection, id: &str, events: Vec<PlanEvent>, now_ms: i64, tz: i32) -> Result<Plan> {
    let mut p = changeable_plan(conn, id)?;
    let was = p.request.targets();
    let today = Day::of_ms(now_ms, tz);
    if let Some(e) = events.iter().find(|e| e.date < today && !was.iter().any(|w| w.date == e.date)) {
        return Err(format!("{} is in the past.", e.title()));
    }
    p.request.length = match events.iter().max_by_key(|e| e.date) {
        Some(e) => PlanLength::Event { date: e.date, name: e.name.clone() },
        None => PlanLength::Weeks { weeks: (p.weeks.len() as u32).clamp(plan::WEEKS_RANGE.0, plan::WEEKS_RANGE.1) },
    };
    p.request.events = events;
    change_plan(conn, p, now_ms, tz)
}

/// Delete a plan: the plan and all its sessions are tombstoned (activities stay, D-48).
pub fn delete_plan(conn: &mut Connection, id: &str, now_ms: i64) -> Result<()> {
    let p = get_plan(conn, id)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    delete_in(&tx, p, now_ms)?;
    tx.commit().map_err(|e| e.to_string())
}

/// The activities of `from..=to` plus any that `sessions` link to (a session moved after
/// it was ridden).
fn paired_activities(sessions: &[PlannedSession], all: &[Activity], from: Day, to: Day, tz: i32) -> Vec<Activity> {
    let mut acts = activities_between(all, tz, from, to);
    for a in all.iter().filter(|a| !a.deleted) {
        if let Some(sid) = &a.session_id
            && sessions.iter().any(|s| &s.id == sid)
            && !acts.iter().any(|x| x.id == a.id)
        {
            acts.push(a.clone());
        }
    }
    acts
}

/// The calendar's session/activity pairing over `from..=to`.
pub fn paired_states(
    sessions: &[PlannedSession],
    all: &[Activity],
    from: Day,
    to: Day,
    library: &BTreeMap<String, Workout>,
    today: Day,
    tz: i32,
) -> Vec<SessionState> {
    plan::session_states(sessions, &paired_activities(sessions, all, from, to, tz), library, tz, today)
}

pub fn calendar(conn: &Connection, from: Day, to: Day, now_ms: i64, tz: i32) -> Result<Calendar> {
    if to < from || to.since(from) > MAX_RANGE_DAYS {
        return Err(format!("Invalid range: {from} to {to}"));
    }
    let today = Day::of_ms(now_ms, tz);
    let sessions = sessions_between(conn, from, to)?;
    let all = storage::list::<Activity>(conn)?;
    let library = library_workouts(conn, &sessions);
    let mut states = paired_states(&sessions, &all, from, to, &library, today, tz);
    fill_can_ease(conn, &sessions, &mut states);
    let plan = active_plan(conn)?;
    let weeks = plan
        .as_ref()
        .map(|p| p.weeks.iter().filter(|w| w.start <= to && w.start.shift(6) >= from).cloned().collect())
        .unwrap_or_default();
    let mut activities: Vec<ActivityBrief> =
        activities_between(&all, tz, from, to).iter().map(|a| ActivityBrief::of(a, tz)).collect();
    activities.sort_by_key(|a| a.start_time);
    let overrides = overrides_between(conn, from, to)?;
    let span = plan.as_ref().and_then(plan_span);
    let days = (0..=to.since(from))
        .map(|k| {
            let date = from.shift(k);
            let o = plan::override_on(&overrides, date);
            let usual = plan
                .as_ref()
                .zip(span)
                .filter(|(_, (a, b))| date >= *a && date <= *b)
                .map(|(p, _)| p.slot_on(date));
            CalendarDay { date, slot: o.or(usual), overridden: o.is_some() }
        })
        .collect();
    Ok(Calendar { sessions, states, activities, weeks, plan, days })
}

// ---------------------------------------------------------------------------
// Rolling availability (D-37)

/// Same slot for the plan: both rest, or the same time.
fn same_slot(a: DaySlot, b: DaySlot) -> bool {
    (!a.is_ride() && !b.is_ride()) || (a.is_ride() == b.is_ride() && a.min() == b.min())
}

/// The rider's slot, cleaned: 15-min steps within 0..=360, a ride day with no time is rest.
fn clean_slot(s: DaySlot) -> DaySlot {
    let minutes = ((s.minutes.min(plan::MAX_SLOT_MIN) + 7) / 15) * 15;
    DaySlot { ride: s.ride && minutes > 0, minutes }
}

/// The plan's grid on `date` when the active plan covers it.
fn usual_slot(p: Option<&Plan>, date: Day) -> Option<DaySlot> {
    let p = p?;
    let (a, b) = plan_span(p)?;
    (date >= a && date <= b).then(|| p.slot_on(date))
}

/// The "Plan my week" window: today .. today + 6 with the slot in force, the plan's
/// usual slot and the sessions of each day.
pub fn availability_window_view(conn: &Connection, now_ms: i64, tz: i32) -> Result<AvailabilityWindow> {
    let today = Day::of_ms(now_ms, tz);
    let end = today.shift(plan::WINDOW_DAYS - 1);
    let p = active_plan(conn)?;
    let overrides = overrides_between(conn, today, end)?;
    let sessions = sessions_between(conn, today, end)?;
    let all = storage::list::<Activity>(conn)?;
    let mut acts = activities_between(&all, tz, today, end);
    for a in all.iter().filter(|a| !a.deleted) {
        if a.session_id.as_ref().is_some_and(|sid| sessions.iter().any(|s| &s.id == sid)) && !acts.iter().any(|x| x.id == a.id) {
            acts.push(a.clone());
        }
    }
    let library = library_workouts(conn, &sessions);
    let mut states = plan::session_states(&sessions, &acts, &library, tz, today);
    fill_can_ease(conn, &sessions, &mut states);
    let mut with_states: Vec<SessionWithState> =
        sessions.into_iter().zip(states).map(|(session, state)| SessionWithState { session, state }).collect();
    let days = (0..plan::WINDOW_DAYS)
        .map(|k| {
            let date = today.shift(k);
            let usual = usual_slot(p.as_ref(), date);
            let o = plan::override_on(&overrides, date);
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut with_states).into_iter().partition(|s| s.session.date == date);
            with_states = rest;
            WindowDay { date, slot: o.or(usual).unwrap_or_default(), usual, overridden: o.is_some(), sessions: mine }
        })
        .collect();
    let weeks = p
        .as_ref()
        .map(|p| p.weeks.iter().filter(|w| w.start <= end && w.start.shift(6) >= today).cloned().collect())
        .unwrap_or_default();
    Ok(AvailabilityWindow { today, days, weeks, has_plan: p.is_some() })
}

/// Add a hand-scheduled group ride (D-56).
pub fn add_group(
    conn: &Connection,
    title: &str,
    date: Day,
    duration_min: u32,
    feel: GroupFeel,
    now_ms: i64,
    tz: i32,
) -> Result<PlannedSession> {
    let today = Day::of_ms(now_ms, tz);
    not_past(date, today)?;
    if !(30..=600).contains(&duration_min) {
        return Err("A group ride lasts between 30 minutes and 10 hours.".into());
    }
    let title = title.trim();
    let title = if title.is_empty() { "Group ride" } else { title };
    let session = plan::group_ride(new_id(), now_ms, date, title.to_string(), duration_min, feel);
    storage::put(conn, &session)?;
    Ok(session)
}

/// Store the rider's slots for some dates of the window: a slot equal to the plan's
/// grid on that date deletes the override (back to usual). Dates outside the window
/// (today to today + 6) are refused. Returns the window.
pub fn set_availability(conn: &mut Connection, days: &[DayAvailability], now_ms: i64, tz: i32) -> Result<AvailabilityWindow> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    store_slots(&tx, days, now_ms, tz)?;
    tx.commit().map_err(|e| e.to_string())?;
    availability_window_view(conn, now_ms, tz)
}

/// [`set_availability`] inside the caller's transaction.
pub fn store_slots(conn: &Connection, days: &[DayAvailability], now_ms: i64, tz: i32) -> Result<()> {
    let today = Day::of_ms(now_ms, tz);
    let end = today.shift(plan::WINDOW_DAYS - 1);
    if let Some(d) = days.iter().find(|d| d.date < today || d.date > end) {
        return Err(format!("{} is outside the next 7 days; availability can only be set for today and the 6 days after.", d.date));
    }
    let p = active_plan(conn)?;
    for d in days {
        let slot = clean_slot(d.slot);
        let usual = usual_slot(p.as_ref(), d.date);
        let stored = storage::get::<Availability>(conn, &d.date.to_string())?;
        let prev = stored.as_ref().map_or(0, |a| a.updated_at);
        if usual.is_some_and(|u| same_slot(u, slot)) || (usual.is_none() && !slot.is_ride()) {
            if let Some(a) = stored.filter(|a| !a.deleted) {
                storage::put(conn, &Availability { deleted: true, updated_at: stamp(now_ms, prev), ..a })?;
            }
        } else if !stored.as_ref().is_some_and(|a| !a.deleted && same_slot(a.slot, slot)) {
            storage::put(conn, &Availability { date: d.date, updated_at: stamp(now_ms, prev), deleted: false, slot })?;
        }
    }
    Ok(())
}

/// The session handed back to the plan: not fixed, not eased, not skipped.
fn released(s: PlannedSession, now_ms: i64) -> PlannedSession {
    let updated_at = stamp(now_ms, s.updated_at);
    let s = plan::undo_ease(&s);
    PlannedSession { pinned: false, skipped: false, auto_note: None, planned_date: s.date, updated_at, ..s }
}

fn touched(s: &PlannedSession) -> bool {
    s.pinned || s.skipped || s.eased_from.is_some() || s.date != s.planned_date
}

/// The rider's word on a done strength session (`None` clears it): the next ones follow.
pub fn strength_feedback(conn: &Connection, id: &str, feedback: Option<Feedback>, now_ms: i64, tz: i32) -> Result<PlannedSession> {
    let mut s = get_session(conn, id)?;
    let all = storage::list::<Activity>(conn)?;
    let (sessions, states) = strength_sessions(conn, &all, Day::of_ms(now_ms, tz), tz)?;
    let done = sessions.iter().zip(&states).any(|(x, st)| x.id == s.id && st.status == SessionStatus::Done);
    if !done {
        return Err("Only a strength session you have done can be rated.".into());
    }
    s.feedback = feedback;
    s.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &s)?;
    Ok(s)
}

/// "Reset" (D-47) on one session: the plan decides about it again.
pub fn reset_session(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let s = get_session(conn, id)?;
    if s.plan_id.is_none() {
        return Err("Only the plan's sessions can be reset.".into());
    }
    storage::put(conn, &released(s, now_ms)).map(|_| ())
}

/// "Reset week" (D-47): every not-done session of the next 7 days that the rider moved,
/// changed or skipped goes back to the plan. Returns how many.
pub fn reset_week(conn: &mut Connection, now_ms: i64, tz: i32) -> Result<usize> {
    let today = Day::of_ms(now_ms, tz);
    let Some(p) = active_plan(conn)? else { return Ok(0) };
    let end = today.shift(plan::WINDOW_DAYS - 1);
    let sessions = sessions_between(conn, today, end)?;
    let all = storage::list::<Activity>(conn)?;
    let library = library_workouts(conn, &sessions);
    let states = paired_states(&sessions, &all, today, end, &library, today, tz);
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut n = 0;
    for (s, st) in sessions.into_iter().zip(states) {
        if s.plan_id.as_deref() == Some(p.id.as_str()) && st.status != SessionStatus::Done && touched(&s) {
            storage::put(&tx, &released(s, now_ms))?;
            n += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n)
}

/// Signals only go on a session that is planned for today, not done, not eased and not
/// a recovery ride (same rule as `plan::signals`).
fn takes_signals(s: &PlannedSession, st: &SessionState) -> bool {
    st.status == SessionStatus::Today
        && !s.is_strength()
        && s.eased_from.is_none()
        && s.role != Role::Recovery
        && !matches!(s.kind, SessionKind::Workout { workout_kind: velo_core::generator::WorkoutKind::Recovery })
}

pub fn today_view(conn: &Connection, now_ms: i64, tz: i32) -> Result<Today> {
    let date = Day::of_ms(now_ms, tz);
    let sessions = sessions_between(conn, date, date)?;
    let acts = storage::list::<Activity>(conn)?;
    let library = library_workouts(conn, &sessions);
    let mut states = plan::session_states(&sessions, &acts, &library, tz, date);
    fill_can_ease(conn, &sessions, &mut states);
    let signals = if sessions.is_empty() {
        Vec::new()
    } else {
        let d: Dashboard = an::dashboard(&without_strength(&acts), &Goals::default(), tz, date, 1);
        plan::signals(&SignalInput {
            form: d.form,
            monotony: d.monotony,
            activities: &acts,
            sessions: &sessions,
            library: &library,
            tz_offset_min: tz,
            today: date,
        })
    };
    let plan = active_plan(conn)?;
    let next = sessions_between(conn, date.shift(1), date.shift(NEXT_DAYS))?.into_iter().find(|s| !s.skipped && !s.is_strength());
    let mut unmatched_rides: Vec<ActivityBrief> = activities_between(&acts, tz, date, date)
        .iter()
        .filter(|a| (a.sport.is_cycling() || a.sport == Sport::Strength) && !states.iter().any(|s| s.activity_id.as_deref() == Some(a.id.as_str())))
        .map(|a| ActivityBrief::of(a, tz))
        .collect();
    unmatched_rides.sort_by_key(|a| a.start_time);
    Ok(Today {
        date,
        sessions: sessions
            .into_iter()
            .zip(states)
            .map(|(session, state)| TodaySession {
                signals: if takes_signals(&session, &state) { signals.clone() } else { Vec::new() },
                session,
                state,
            })
            .collect(),
        week: plan.as_ref().and_then(|p| p.week_of(date).cloned()),
        next,
        has_plan: plan.is_some(),
        unmatched_rides,
    })
}

/// Move a session (never to a day before today). The plan then leaves it there (D-34).
pub fn move_session(conn: &Connection, id: &str, date: Day, now_ms: i64, tz: i32) -> Result<PlannedSession> {
    not_past(date, Day::of_ms(now_ms, tz))?;
    let mut s = get_session(conn, id)?;
    if s.plan_id.is_some() && s.kind == SessionKind::Event && s.date != date {
        return Err("Change a race's date in the plan's races.".into());
    }
    s.date = date;
    s.pinned = true;
    s.skipped = false;
    s.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &s)?;
    Ok(s)
}

/// Skip (or un-skip) a session.
pub fn skip_session(conn: &Connection, id: &str, skipped: bool, now_ms: i64) -> Result<PlannedSession> {
    let mut s = get_session(conn, id)?;
    s.skipped = skipped;
    s.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &s)?;
    Ok(s)
}

/// "Not this ride": the session never matches that ride, and drops it if it was linked.
pub fn refuse_ride(conn: &Connection, id: &str, activity_id: &str, now_ms: i64) -> Result<PlannedSession> {
    let mut s = get_session(conn, id)?;
    if !s.refused.iter().any(|a| a == activity_id) {
        s.refused.push(activity_id.to_string());
    }
    if s.activity_id.as_deref() == Some(activity_id) {
        s.activity_id = None;
    }
    s.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &s)?;
    Ok(s)
}

/// "Count this ride": link it to the session (a link wins over resemblance) and lift a refusal.
/// Only a ride (cycling family, as matching) can count for a session, a strength workout for
/// a strength one.
pub fn count_ride(conn: &Connection, id: &str, activity_id: &str, now_ms: i64) -> Result<PlannedSession> {
    let mut s = get_session(conn, id)?;
    let a = storage::get::<Activity>(conn, activity_id)?.filter(|a| !a.deleted).ok_or("Activity not found")?;
    if s.is_strength() && a.sport != Sport::Strength {
        return Err("Only a strength workout can count for this session.".into());
    }
    if !s.is_strength() && !a.sport.is_cycling() {
        return Err("Only a ride can count for a session.".into());
    }
    s.refused.retain(|a| a != activity_id);
    s.activity_id = Some(activity_id.to_string());
    s.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &s)?;
    Ok(s)
}

pub fn ease_session(conn: &Connection, id: &str, undo: bool, now_ms: i64) -> Result<PlannedSession> {
    let s = get_session(conn, id)?;
    if s.is_strength() {
        return Err("A strength session has no easier version.".into());
    }
    let mut out = if undo {
        plan::undo_ease(&s)
    } else {
        let Env { rider, profile, .. } = env(conn)?;
        plan::ease_from_kind(&s, ease_base(conn, &s), &rider, &profile)
    };
    // The rider's choice: the plan keeps it.
    out.pinned = true;
    out.auto_note = None;
    out.updated_at = stamp(now_ms, s.updated_at);
    storage::put(conn, &out)?;
    Ok(out)
}

/// A library workout scheduled by hand: `planId: null`, role `test` for an FTP test,
/// `key` for threshold or harder (threshold, VO2max, anaerobic, mixed), else `easy`;
/// duration and TSS from the workout. Never before today.
pub fn schedule(conn: &Connection, workout_id: &str, date: Day, now_ms: i64, tz: i32) -> Result<PlannedSession> {
    use crate::library::Category as C;
    not_past(date, Day::of_ms(now_ms, tz))?;
    let w = crate::library::get_live(conn, workout_id)?;
    let role = match w.category() {
        C::FtpTest => Role::Test,
        C::Threshold | C::Vo2max | C::Anaerobic | C::Mixed => Role::Key,
        _ => Role::Easy,
    };
    let s = PlannedSession {
        id: new_id(),
        updated_at: now_ms,
        deleted: false,
        plan_id: None,
        date,
        planned_date: date,
        role,
        kind: SessionKind::Library { workout_id: workout_id.to_string() },
        title: w.workout.name.clone(),
        duration_min: (f64::from(w.workout.total_duration_s()) / 60.0).round() as u32,
        target_tss: (workout::estimate_tss(&w.workout) * 10.0).round() / 10.0,
        intensity: 3,
        workout: None,
        format_id: None,
        skipped: false,
        activity_id: None,
        eased_from: None,
        pinned: false,
        auto_note: None,
        for_event: None,
        asked_tss: None,
        refused: Vec::new(),
        feedback: None,
    };
    storage::put(conn, &s)?;
    Ok(s)
}

pub fn delete_session(conn: &Connection, id: &str, now_ms: i64) -> Result<()> {
    let s = get_session(conn, id)?;
    let s = PlannedSession { deleted: true, updated_at: stamp(now_ms, s.updated_at), ..s };
    storage::put(conn, &s).map(|_| ())
}

/// What `ride_load_session` plays: the embedded workout (an FTP test without one gets
/// `plan::ramp_test`), or the library workout of a `library` session (its id returned
/// too). `ride_load_session` plays its indoor form (D-46). Events have nothing to play
/// unless eased.
pub fn session_workout(conn: &Connection, id: &str) -> Result<(Workout, Option<String>)> {
    let s = get_session(conn, id)?;
    match &s.kind {
        SessionKind::Library { workout_id } => {
            let w = crate::library::get_live(conn, workout_id)?;
            Ok((w.workout, Some(workout_id.clone())))
        }
        SessionKind::FtpTest => Ok((s.workout.unwrap_or_else(plan::ramp_test), None)),
        SessionKind::Workout { .. } => s.workout.map(|w| (w, None)).ok_or_else(|| "This session has no workout".into()),
        SessionKind::Event => s.workout.map(|w| (w, None)).ok_or_else(|| "Events have no workout to ride".into()),
        SessionKind::Strength { .. } => Err("Strength sessions run on the watch".into()),
        SessionKind::GroupRide { .. } => Err("Group rides have no workout to ride".into()),
    }
}

/// The plan's workouts as a zip (`WeekNN/WeekNN_DayN_Title.zwo`, stored, no
/// compression) and the suggested file name.
pub fn export_zip(conn: &Connection, id: &str) -> Result<(Vec<u8>, String)> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let p = get_plan(conn, id)?;
    let (from, to) = plan_span(&p).ok_or("The plan has no weeks")?;
    let sessions = sessions_between(conn, from, to)?;
    let files = plan::export_names(&p, &sessions);
    if files.is_empty() {
        return Err("The plan has no workouts to export".into());
    }
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, w) in files {
        z.start_file(name, opts).map_err(|e| e.to_string())?;
        z.write_all(velo_core::zwo::write(&w).as_bytes()).map_err(|e| e.to_string())?;
    }
    let bytes = z.finish().map_err(|e| e.to_string())?.into_inner();
    let name = crate::library::export_file_name(&p.name);
    let name = format!("{}.zip", name.strip_suffix(".zwo").unwrap_or(&name));
    Ok((bytes, name))
}

/// The estimated FTP of a finished ramp test: the activity must be linked (`sessionId`)
/// to an `ftpTest` session and have a best 60 s power; `None` otherwise.
pub fn ftp_estimate(conn: &Connection, activity_id: &str) -> Result<Option<FtpEstimate>> {
    let a = storage::get::<Activity>(conn, activity_id)?.filter(|a| !a.deleted).ok_or("Activity not found")?;
    let Some(sid) = &a.session_id else { return Ok(None) };
    let Some(s) = storage::get::<PlannedSession>(conn, sid)? else { return Ok(None) };
    if s.kind != SessionKind::FtpTest {
        return Ok(None);
    }
    let best = a
        .analysis
        .as_ref()
        .and_then(|x| x.power_bests.iter().find(|b| b.duration_s == 60))
        .map(|b| b.watts)
        .filter(|w| w.is_finite() && *w > 0.0);
    Ok(best.map(|b| FtpEstimate { best60_w: b, ftp_w: plan::ramp_ftp(b) }))
}

/// Dashboard additions (`analytics_dashboard`): the fitness projection with the planned
/// load (today, then up to 6 weeks or to the active plan's end; empty without an active
/// plan or once it ended) and the active plan's weeks among the displayed ones: their targets, and
/// for the current one what is ridden plus what is still to ride, as Today shows it (D-40).
pub fn dashboard_extras(conn: &Connection, d: &Dashboard, acts: &[Activity], tz: i32) -> Result<(Vec<Fitness>, Vec<PlannedWeekTss>)> {
    let Some(p) = active_plan(conn)? else { return Ok((Vec::new(), Vec::new())) };
    let today = d.today;
    let mut planned_weeks: Vec<PlannedWeekTss> = match (d.weeks.first(), d.weeks.last()) {
        (Some(f), Some(l)) => p
            .weeks
            .iter()
            .filter(|w| w.start >= f.start && w.start <= l.start)
            .map(|w| PlannedWeekTss { start: w.start, tss: w.target_tss })
            .collect(),
        _ => Vec::new(),
    };
    let Some((_, end)) = plan_span(&p) else { return Ok((Vec::new(), planned_weeks)) };
    if end < today {
        return Ok((Vec::new(), planned_weeks));
    }
    let days = end.since(today).min(PROJECTION_DAYS);
    let last = today.shift(days);
    let sessions = sessions_between(conn, today, last)?;
    let acts = activities_between(acts, tz, today, last);
    let library = library_workouts(conn, &sessions);
    let states = plan::session_states(&sessions, &acts, &library, tz, today);
    let fit_today = d.fitness.last().copied().filter(|f| f.date == today);
    let projection = plan::projection(fit_today, &sessions, &states, today, days as u32);
    let monday = today.week_start();
    if let (Some(w), Some(ridden)) = (planned_weeks.iter_mut().find(|w| w.start == monday), d.weeks.iter().find(|w| w.start == monday)) {
        // The projection's load for today starts from what is already ridden today.
        let to_ride: f64 = projection.iter().filter(|f| f.date <= monday.shift(6)).map(|f| f.load).sum::<f64>() - fit_today.map_or(0.0, |f| f.load);
        w.tss = ridden.load + to_ride;
    }
    Ok((projection, planned_weeks))
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn plan_context(app: AppHandle, tz_offset_min: i32) -> Result<PlanContext> {
    blocking(app, move |db| {
        crate::wear::note_tz(tz_offset_min);
        context(&db.conn(), storage::now_ms(), tz_offset_min)
    })
    .await
}

#[tauri::command]
pub async fn plan_preview(app: AppHandle, request: PlanRequest, tz_offset_min: i32) -> Result<PlanDraft> {
    blocking(app, move |db| preview(&db.conn(), request, storage::now_ms(), tz_offset_min)).await
}

#[tauri::command]
pub async fn plan_create(app: AppHandle, request: PlanRequest, tz_offset_min: i32) -> Result<Plan> {
    changing(app, tz_offset_min, move |c, now, tz| create(c, request, now, tz)).await
}

#[tauri::command]
pub async fn plan_regrid_preview(app: AppHandle, id: String, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day, tz_offset_min: i32) -> Result<Vec<RegridWeek>> {
    blocking(app, move |db| regrid_preview(&db.conn(), &id, grid, rest_days, from, storage::now_ms(), tz_offset_min)).await
}

#[tauri::command]
pub async fn plan_regrid(app: AppHandle, id: String, grid: [DaySlot; 7], rest_days: Option<u8>, from: Day, tz_offset_min: i32) -> Result<Plan> {
    blocking(app, move |db| regrid_apply(&mut db.conn(), &id, grid, rest_days, from, storage::now_ms(), tz_offset_min)).await
}

/// Change the races of the active plan (D-61).
#[tauri::command]
pub async fn plan_set_events(app: AppHandle, id: String, events: Vec<PlanEvent>, tz_offset_min: i32) -> Result<Plan> {
    blocking(app, move |db| set_events(&mut db.conn(), &id, events, storage::now_ms(), tz_offset_min)).await
}

/// Bring the plan up to date ([`adapt`]), when a screen that shows it opens; not during a
/// ride. Returns whether anything changed.
#[tauri::command]
pub async fn plan_adapt(app: AppHandle, tz_offset_min: i32) -> Result<bool> {
    if app.state::<crate::ride::Rides>().riding() {
        return Ok(false);
    }
    blocking(app, move |db| adapt(&mut db.conn(), storage::now_ms(), tz_offset_min)).await
}

/// Delete the plan and all its sessions (D-48).
#[tauri::command]
pub async fn plan_delete(app: AppHandle, id: String) -> Result<()> {
    blocking(app, move |db| delete_plan(&mut db.conn(), &id, storage::now_ms())).await
}

/// The rest policy of a loading week for `request` and the stored training profile (D-53).
#[tauri::command]
pub async fn plan_rest_policy(app: AppHandle, request: PlanRequest) -> Result<RestPolicy> {
    blocking(app, move |db| {
        let Env { profile, .. } = env(&db.conn())?;
        let (min_rest, max_streak) = plan::rest_policy(&profile, &request, plan::Phase::Build);
        Ok(RestPolicy { min_rest, max_streak })
    })
    .await
}

#[tauri::command]
pub async fn calendar_range(app: AppHandle, from: Day, to: Day, tz_offset_min: i32) -> Result<Calendar> {
    blocking(app, move |db| {
        crate::wear::note_tz(tz_offset_min);
        calendar(&db.conn(), from, to, storage::now_ms(), tz_offset_min)
    })
    .await
}

#[tauri::command]
pub async fn availability_window(app: AppHandle, tz_offset_min: i32) -> Result<AvailabilityWindow> {
    blocking(app, move |db| availability_window_view(&db.conn(), storage::now_ms(), tz_offset_min)).await
}

#[tauri::command]
pub async fn availability_set(app: AppHandle, days: Vec<DayAvailability>, tz_offset_min: i32) -> Result<AvailabilityWindow> {
    changing(app.clone(), tz_offset_min, move |c, now, tz| set_availability(c, &days, now, tz)).await?;
    blocking(app, move |db| availability_window_view(&db.conn(), storage::now_ms(), tz_offset_min)).await
}

#[tauri::command]
pub async fn session_add_group(app: AppHandle, title: String, date: Day, duration_min: u32, feel: GroupFeel, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, tz| add_group(c, &title, date, duration_min, feel, now, tz)).await
}

/// Returns how many sessions went back to the plan.
#[tauri::command]
pub async fn week_reset(app: AppHandle, tz_offset_min: i32) -> Result<usize> {
    changing(app, tz_offset_min, reset_week).await
}

#[tauri::command]
pub async fn session_reset(app: AppHandle, id: String, tz_offset_min: i32) -> Result<()> {
    changing(app, tz_offset_min, move |c, now, _| reset_session(c, &id, now)).await
}

#[tauri::command]
pub async fn today(app: AppHandle, tz_offset_min: i32) -> Result<Today> {
    blocking(app, move |db| {
        crate::wear::note_tz(tz_offset_min);
        today_view(&db.conn(), storage::now_ms(), tz_offset_min)
    })
    .await
}

#[tauri::command]
pub async fn session_move(app: AppHandle, id: String, date: Day, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, tz| move_session(c, &id, date, now, tz)).await
}

#[tauri::command]
pub async fn session_skip(app: AppHandle, id: String, skipped: bool, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, _| skip_session(c, &id, skipped, now)).await
}

#[tauri::command]
pub async fn session_refuse_ride(app: AppHandle, id: String, activity_id: String, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, _| refuse_ride(c, &id, &activity_id, now)).await
}

#[tauri::command]
pub async fn session_count_ride(app: AppHandle, id: String, activity_id: String, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, _| count_ride(c, &id, &activity_id, now)).await
}

#[tauri::command]
pub async fn session_ease(app: AppHandle, id: String, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, _| ease_session(c, &id, false, now)).await
}

/// "Too hard" / "Too easy" on a done strength session (D-63).
#[tauri::command]
pub async fn session_feedback(app: AppHandle, id: String, feedback: Option<Feedback>, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, tz| strength_feedback(c, &id, feedback, now, tz)).await
}

#[tauri::command]
pub async fn session_undo_ease(app: AppHandle, id: String, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, _| ease_session(c, &id, true, now)).await
}

#[tauri::command]
pub async fn session_schedule(app: AppHandle, workout_id: String, date: Day, tz_offset_min: i32) -> Result<PlannedSession> {
    changing(app, tz_offset_min, move |c, now, tz| schedule(c, &workout_id, date, now, tz)).await
}

/// The wizard's goal cards: every goal's intensity focus in `style` (display only).
#[tauri::command]
pub fn plan_goal_focus(style: PlanStyle) -> Vec<GoalFocus> {
    plan::goal_focus_all(style)
}

#[tauri::command]
pub async fn session_delete(app: AppHandle, id: String, tz_offset_min: i32) -> Result<()> {
    changing(app, tz_offset_min, move |c, now, _| delete_session(c, &id, now)).await
}

#[tauri::command]
pub async fn activity_ftp_estimate(app: AppHandle, id: String) -> Result<Option<FtpEstimate>> {
    blocking(app, move |db| ftp_estimate(&db.conn(), &id)).await
}

/// Save dialog (desktop) or the system "create document" picker (Android, SAF), then
/// write the plan's workouts as a zip of `.zwo` files. Returns the chosen location, or
/// `null` when cancelled.
#[tauri::command]
pub async fn plan_export_zwo(app: AppHandle, id: String) -> Result<Option<String>> {
    use std::io::Write;
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_fs::{FsExt, OpenOptions};

    let (bytes, file_name) = export_zip(&app.state::<Db>().conn(), &id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_file_name(&file_name);
    #[cfg(target_os = "android")]
    let dialog = dialog.add_filter("ZIP", &["application/zip"]);
    #[cfg(not(target_os = "android"))]
    let dialog = dialog.add_filter("Zip archive", &["zip"]);
    dialog.save_file(move |p| {
        let _ = tx.send(p);
    });
    let Some(path) = rx.await.map_err(|e| e.to_string())? else { return Ok(None) };
    let shown = path.to_string();
    let mut opts = OpenOptions::new();
    opts.read(false).write(true).create(true).truncate(true);
    let mut f = app.fs().open(path, opts).map_err(|e| format!("cannot open {shown}: {e}"))?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.sync_all().ok();
    Ok(Some(shown))
}

/// Run a change on a blocking thread, then bring the plan up to date with it.
async fn changing<T: Send + 'static>(
    app: AppHandle,
    tz: i32,
    f: impl FnOnce(&mut Connection, i64, i32) -> Result<T> + Send + 'static,
) -> Result<T> {
    blocking(app, move |db| {
        let now = storage::now_ms();
        let mut conn = db.conn();
        let out = f(&mut conn, now, tz)?;
        adapt_after(&mut conn, now, tz);
        Ok(out)
    })
    .await
}

/// Run a command on a blocking thread. Every command that reads or changes the database goes
/// through here: on the UI thread it would freeze the screen, if only while it waits for the
/// connection. The exceptions are quick settings whose order matters.
pub(crate) async fn blocking<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&Db) -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<Db>())).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{activity, endurance, plan_request, slot, NOW, TZ};
    use velo_core::activity::Source;

    fn today() -> Day {
        Day::of_ms(NOW, TZ)
    }

    fn db() -> Connection {
        let c = storage::open_in_memory().unwrap();
        storage::save_rider_settings(&c, 250.0, 70.0, 1).unwrap();
        c
    }

    /// A 2-minute indoor ride at 200 W starting at noon (local) on `day`.
    fn ride(id: &str, day: Day, session_id: Option<&str>) -> Activity {
        let mut a = activity(id, Sport::IndoorCycling, Source::App, day.start_ms(TZ) + 12 * 3_600_000);
        a.session_id = session_id.map(Into::into);
        a
    }

    fn session(id: &str, date: Day, plan_id: Option<&str>, kind: SessionKind) -> PlannedSession {
        PlannedSession { plan_id: plan_id.map(Into::into), ..crate::testutil::session(id, date, kind) }
    }

    fn plan_sessions(c: &Connection, plan_id: &str) -> Vec<PlannedSession> {
        storage::list::<PlannedSession>(c).unwrap().into_iter().filter(|s| s.plan_id.as_deref() == Some(plan_id)).collect()
    }

    #[test]
    fn plan_and_session_round_trip() {
        let mut c = db();
        let p = create(&mut c, plan_request(today().shift(1), 4), NOW, TZ).unwrap();
        assert_eq!(p.id.len(), 26);
        assert_eq!(storage::get::<Plan>(&c, &p.id).unwrap(), Some(p.clone()));
        assert_eq!(get_plan(&c, &p.id).unwrap(), p);
        let ss = plan_sessions(&c, &p.id);
        assert!(!ss.is_empty());
        assert!(ss.iter().all(|s| s.id.len() == 26 && s.updated_at == NOW && s.workout.is_some()));
        // sort_key = day: a date range query
        let first = p.weeks[0].start;
        let week1 = sessions_between(&c, first, first.shift(6)).unwrap();
        assert!(!week1.is_empty());
        assert!(week1.iter().all(|s| s.date >= first && s.date <= first.shift(6)));
        assert!(week1.windows(2).all(|w| w[0].date <= w[1].date));
        let v = serde_json::to_value(&ss[0]).unwrap();
        assert!(v.get("plannedDate").is_some() && v.get("planId").is_some());
        assert_eq!(storage::record_counts(&c).unwrap().iter().find(|(k, _)| k == "plan").map(|x| x.1), Some(1));
    }

    #[test]
    fn create_deletes_the_existing_plan_and_all_its_sessions() {
        let mut c = db();
        let t = today();
        let a = create(&mut c, plan_request(t.shift(-14), 6), NOW - 14 * 86_400_000, TZ).unwrap();
        let a_sessions = plan_sessions(&c, &a.id);
        // a ridden session goes too; the activity stays
        let done = a_sessions.iter().find(|s| s.date < t).unwrap().clone();
        storage::put(&c, &ride("R1", done.date, Some(&done.id))).unwrap();
        let b = create(&mut c, plan_request(t.shift(1), 4), NOW, TZ).unwrap();
        assert!(get_plan(&c, &a.id).is_err());
        assert!(storage::get::<Plan>(&c, &a.id).unwrap().unwrap().deleted);
        assert_eq!(active_plan(&c).unwrap().map(|p| p.id), Some(b.id.clone()));
        assert!(plan_sessions(&c, &a.id).is_empty());
        for s in &a_sessions {
            assert!(storage::get::<PlannedSession>(&c, &s.id).unwrap().unwrap().deleted);
        }
        assert!(storage::get::<Activity>(&c, "R1").unwrap().is_some_and(|a| !a.deleted));
        assert!(!plan_sessions(&c, &b.id).is_empty());
    }

    #[test]
    fn delete_plan_tombstones_the_plan_and_its_sessions() {
        let mut c = db();
        let t = today();
        let p = create(&mut c, plan_request(t.shift(-7), 4), NOW - 7 * 86_400_000, TZ).unwrap();
        storage::put(&c, &session("M", t.shift(1), None, endurance())).unwrap();
        delete_plan(&mut c, &p.id, NOW).unwrap();
        assert!(get_plan(&c, &p.id).is_err());
        assert!(active_plan(&c).unwrap().is_none());
        assert!(plan_sessions(&c, &p.id).is_empty());
        assert!(get_session(&c, "M").is_ok(), "hand-scheduled sessions stay");
        assert!(delete_plan(&mut c, "nope", NOW).is_err());
    }

    #[test]
    fn refuse_then_count_round_trip() {
        let c = db();
        storage::put(&c, &ride("A1", today(), None)).unwrap();
        let mut s = session("S", today(), None, endurance());
        s.activity_id = Some("A1".into());
        storage::put(&c, &s).unwrap();
        let r = refuse_ride(&c, "S", "A1", NOW + 1).unwrap();
        assert_eq!((r.refused.clone(), r.activity_id.clone()), (vec!["A1".to_string()], None));
        let r = refuse_ride(&c, "S", "A1", NOW + 2).unwrap();
        assert_eq!(r.refused, vec!["A1".to_string()]);
        let k = count_ride(&c, "S", "A1", NOW + 3).unwrap();
        assert_eq!((k.refused.is_empty(), k.activity_id.as_deref()), (true, Some("A1")));
        assert_eq!(get_session(&c, "S").unwrap().activity_id.as_deref(), Some("A1"));
        // Refusing a ride other than the linked one keeps the link.
        let r = refuse_ride(&c, "S", "A2", NOW + 4).unwrap();
        assert_eq!((r.refused, r.activity_id.as_deref()), (vec!["A2".to_string()], Some("A1")));
    }

    #[test]
    fn only_a_ride_counts_for_a_session() {
        let c = db();
        storage::put(&c, &session("S", today(), None, endurance())).unwrap();
        let mut run = ride("run", today(), None);
        run.sport = Sport::Running;
        storage::put(&c, &run).unwrap();
        assert!(count_ride(&c, "S", "run", NOW + 1).is_err());
        assert!(count_ride(&c, "S", "nope", NOW + 1).is_err());
        assert_eq!(get_session(&c, "S").unwrap().activity_id, None, "nothing written");
        storage::put(&c, &Activity { sport: Sport::GravelCycling, ..ride("gravel", today(), None) }).unwrap();
        assert_eq!(count_ride(&c, "S", "gravel", NOW + 2).unwrap().activity_id.as_deref(), Some("gravel"));
    }

    #[test]
    fn refuse_bumps_updated_at() {
        let c = db();
        storage::put(&c, &ride("A1", today(), None)).unwrap();
        let s = session("S", today(), None, endurance());
        storage::put(&c, &s).unwrap();
        let r = refuse_ride(&c, "S", "A1", NOW + 5).unwrap();
        assert!(r.updated_at > s.updated_at);
        let k = count_ride(&c, "S", "A1", NOW + 6).unwrap();
        assert!(k.updated_at > r.updated_at);
    }

    #[test]
    fn move_skip_ease_and_undo() {
        let mut c = db();
        let p = create(&mut c, plan_request(today().shift(1), 4), NOW, TZ).unwrap();
        let s = plan_sessions(&c, &p.id).into_iter().find(|s| s.role == Role::Key).unwrap();
        let to = s.date.shift(1);
        let m = move_session(&c, &s.id, to, NOW + 1, TZ).unwrap();
        assert_eq!((m.date, m.planned_date, m.pinned), (to, s.planned_date, true));
        assert!(m.updated_at > s.updated_at);
        assert_eq!(get_session(&c, &s.id).unwrap().date, to);
        let others: Vec<_> = plan_sessions(&c, &p.id).into_iter().filter(|x| x.id != s.id).collect();
        assert!(others.iter().all(|x| x.updated_at == NOW));
        let k = skip_session(&c, &s.id, true, NOW + 2).unwrap();
        assert!(k.skipped);
        let k = skip_session(&c, &s.id, false, NOW + 3).unwrap();
        assert!(!k.skipped);
        let e = ease_session(&c, &s.id, false, NOW + 4).unwrap();
        assert!(e.eased_from.is_some() && e.target_tss < s.target_tss);
        let u = ease_session(&c, &s.id, true, NOW + 5).unwrap();
        assert!(u.eased_from.is_none());
        assert_eq!((u.kind.clone(), u.title.clone()), (s.kind.clone(), s.title.clone()));
        assert!(u.updated_at > e.updated_at);
        let man = session("M", today().shift(2), None, endurance());
        storage::put(&c, &man).unwrap();
        let past_end = p.weeks.last().unwrap().start.shift(9);
        assert_eq!(move_session(&c, "M", past_end, NOW + 6, TZ).unwrap().date, past_end);
        delete_session(&c, "M", NOW + 7).unwrap();
        assert!(get_session(&c, "M").is_err());
    }

    #[test]
    fn today_and_calendar_assembly() {
        let c = db();
        let t = today();
        let p = Plan {
            id: "P".into(),
            updated_at: 1,
            deleted: false,
            created_at: 1,
            name: "Plan".into(),
            request: plan_request(t.week_start(), 4),
            weeks: (0..4)
                .map(|i| PlanWeek {
                    index: i + 1,
                    start: t.week_start().shift(7 * i as i32),
                    phase: velo_core::plan::Phase::Base,
                    target_tss: 300.0,
                    target_min: 300,
                    asked_tss: None,
                })
                .collect(),
            grid_changes: Vec::new(),
            anchor: None,
        };
        storage::put(&c, &p).unwrap();
        storage::put(&c, &session("A", t, Some("P"), endurance())).unwrap();
        storage::put(&c, &session("B", t.shift(2), Some("P"), endurance())).unwrap();
        storage::put(&c, &session("C", t.shift(-1), Some("P"), endurance())).unwrap();
        let mut skipped = session("D", t.shift(1), Some("P"), endurance());
        skipped.skipped = true;
        storage::put(&c, &skipped).unwrap();
        // Ridden from session A: the ride carries its name.
        storage::put(&c, &Activity { workout_name: Some("Session A".into()), ..ride("R", t, None) }).unwrap();
        storage::put(&c, &ride("X", t.shift(-3), None)).unwrap();
        // Unmatched that day: a second ride (offered to "Count this ride") and a run (not).
        storage::put(&c, &Activity { start_time: t.start_ms(TZ) + 8 * 3_600_000, ..ride("R2", t, None) }).unwrap();
        storage::put(&c, &Activity { sport: Sport::Running, start_time: t.start_ms(TZ) + 14 * 3_600_000, ..ride("RUN", t, None) }).unwrap();

        let td = today_view(&c, NOW, TZ).unwrap();
        assert_eq!(td.date, t);
        assert!(td.has_plan);
        assert_eq!(td.week.as_ref().map(|w| w.index), Some(1));
        assert_eq!(td.sessions.len(), 1);
        assert_eq!(td.sessions[0].state.status, SessionStatus::Done);
        assert_eq!(td.sessions[0].state.activity_id.as_deref(), Some("R"));
        assert!(td.sessions[0].signals.is_empty());
        assert_eq!(td.unmatched_rides.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["R2"]);
        assert_eq!(td.next.as_ref().map(|s| s.id.as_str()), Some("B"), "skipped sessions are not 'next'");
        let v = serde_json::to_value(&td).unwrap();
        assert_eq!(v["sessions"][0]["id"], "A", "session fields flattened");
        assert_eq!(v["sessions"][0]["state"]["status"], "done");
        assert!(v.get("hasPlan").is_some());
        let cal = calendar(&c, t.shift(-3), t.shift(3), NOW, TZ).unwrap();
        let ids: Vec<&str> = cal.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["C", "A", "D", "B"]);
        let st: Vec<SessionStatus> = cal.states.iter().map(|s| s.status).collect();
        assert_eq!(st, [SessionStatus::Missed, SessionStatus::Done, SessionStatus::Skipped, SessionStatus::Planned]);
        assert_eq!(cal.activities.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["X", "R2", "R", "RUN"]);
        assert_eq!(cal.activities[2].day, t);
        assert!(!cal.weeks.is_empty() && cal.weeks.iter().all(|w| w.start <= t.shift(3)));
        assert_eq!(cal.plan.as_ref().map(|p| p.id.as_str()), Some("P"));
        assert!(calendar(&c, t, t.shift(-1), NOW, TZ).is_err());

        // dashboard additions
        let acts = storage::list::<Activity>(&c).unwrap();
        let base = an::dashboard(&acts, &Goals::default(), TZ, t, 42);
        let (proj, weeks) = dashboard_extras(&c, &base, &acts, TZ).unwrap();
        let end = p.weeks.last().unwrap().start.shift(6);
        assert_eq!(proj.len() as i32, end.since(t).min(PROJECTION_DAYS) + 1);
        assert_eq!(proj[0].date, t);
        assert_eq!(proj[2].load, 50.0, "B's target TSS");
        assert_eq!(proj[1].load, 0.0, "skipped");
        assert_eq!(weeks.len(), 1, "only the current week is among the 12 displayed");
        let still = if t.shift(2) <= t.week_start().shift(6) { 50.0 } else { 0.0 };
        let ridden = base.weeks.last().unwrap().load;
        assert!((weeks[0].tss - ridden - still).abs() < 1e-6, "ridden, plus B if it falls in this week: {}", weeks[0].tss);
    }

    #[test]
    fn ride_source_of_a_session() {
        let c = db();
        let t = today();
        storage::put(&c, &session("T", t, None, SessionKind::FtpTest)).unwrap();
        let (w, wid) = session_workout(&c, "T").unwrap();
        assert_eq!((w.name.as_str(), wid), ("Ramp test", None));
        storage::put(&c, &session("O", t, None, SessionKind::Event)).unwrap();
        assert!(session_workout(&c, "O").is_err());
        crate::library::seed(&c, 1).unwrap();
        let lib = storage::list::<crate::library::StoredWorkout>(&c).unwrap().remove(0);
        let s = schedule(&c, &lib.id, t.shift(1), NOW, TZ).unwrap();
        assert_eq!((s.plan_id.clone(), s.date, s.planned_date), (None, t.shift(1), t.shift(1)));
        assert!(s.target_tss > 0.0 && s.duration_min > 0);
        let (w, wid) = session_workout(&c, &s.id).unwrap();
        assert_eq!((w.name, wid), (lib.workout.name.clone(), Some(lib.id.clone())));
        assert!(schedule(&c, "missing", t, NOW, TZ).is_err());
    }

    #[test]
    fn ftp_estimate_needs_a_linked_test_session() {
        let c = db();
        let t = today();
        storage::put(&c, &session("T", t, None, SessionKind::FtpTest)).unwrap();
        storage::put(&c, &session("E", t, None, endurance())).unwrap();
        storage::put(&c, &ride("R1", t, Some("T"))).unwrap();
        storage::put(&c, &ride("R2", t, Some("E"))).unwrap();
        storage::put(&c, &ride("R3", t, None)).unwrap();
        let e = ftp_estimate(&c, "R1").unwrap().unwrap();
        assert_eq!((e.best60_w, e.ftp_w), (200.0, 150.0));
        assert_eq!(ftp_estimate(&c, "R2").unwrap(), None);
        assert_eq!(ftp_estimate(&c, "R3").unwrap(), None);
        assert!(ftp_estimate(&c, "nope").is_err());
        let v = serde_json::to_value(e).unwrap();
        assert!(v.get("best60W").is_some() && v.get("ftpW").is_some());
    }

    #[test]
    fn export_zip_holds_one_zwo_per_indoor_workout() {
        use std::io::Read;
        let mut c = db();
        let p = create(&mut c, plan_request(today().shift(1), 4), NOW, TZ).unwrap();
        let (bytes, name) = export_zip(&c, &p.id).unwrap();
        assert!(name.ends_with(".zip") && !name.contains(".zwo"));
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert!(!z.is_empty());
        let mut f = z.by_index(0).unwrap();
        assert!(f.name().unwrap().starts_with("Week01/Week01_Day"));
        assert_eq!(f.compression(), zip::CompressionMethod::Stored);
        let mut xml = String::new();
        f.read_to_string(&mut xml).unwrap();
        assert!(velo_core::zwo::parse(&xml).is_ok());
    }

    #[test]
    fn current_load_from_the_last_28_days() {
        let t = today();
        assert_eq!(current_load(&[], TZ, t), CurrentLoad::default());
        let acts = [ride("a", t, None), ride("b", t.shift(-27), None), ride("old", t.shift(-28), None)];
        let cur = current_load(&acts, TZ, t);
        let load = acts[0].load().unwrap();
        assert!((cur.weekly_tss.unwrap() - 2.0 * load / 4.0).abs() < 1e-9);
        assert!((cur.weekly_hours.unwrap() - 2.0 * 120.0 / 3600.0 / 4.0).abs() < 1e-9);
        assert!(cur.ctl > 0.0);
        let c = db();
        let ctx = context(&c, NOW, TZ).unwrap();
        assert!(ctx.profile.is_none() && ctx.active_plan.is_none() && ctx.current_weekly_tss.is_none());
        assert!(preview(&c, plan_request(t.shift(1), 4), NOW, TZ).unwrap().sessions.iter().all(|s| s.workout.is_none()));
        assert!(preview(&c, plan_request(t.shift(1), 2), NOW, TZ).is_err());
    }

    /// A library workout (30 min at 50 %, or `w` minutes of steady `p`) with a forced category.
    fn lib_workout(c: &Connection, id: &str, cat: crate::library::Category, min: u32, p: f64) {
        use velo_core::workout::Block;
        let w = Workout {
            name: format!("W {id}"),
            blocks: vec![Block::steady(min * 60, p)],
            ..Default::default()
        };
        let r = crate::library::StoredWorkout {
            id: id.into(),
            updated_at: 1,
            deleted: false,
            created_at: 1,
            source: crate::library::WorkoutSource::Created,
            favorite: false,
            category_override: Some(cat),
            last_ridden_at: None,
            workout: w,
        };
        storage::put(c, &r).unwrap();
    }

    const CATEGORIES: [crate::library::Category; 9] = {
        use crate::library::Category as C;
        [C::Recovery, C::Endurance, C::Tempo, C::SweetSpot, C::Threshold, C::Vo2max, C::Anaerobic, C::Mixed, C::FtpTest]
    };

    #[test]
    fn easier_on_a_library_session_never_gets_harder() {
        use velo_core::plan::kind_rank;
        let c = db();
        let t = today();
        for (i, cat) in CATEGORIES.into_iter().enumerate() {
            for (min, p) in [(30, 0.5), (45, 0.65), (60, 0.8), (90, 0.7)] {
                let wid = format!("W{i}-{min}");
                lib_workout(&c, &wid, cat, min, p);
                let s = schedule(&c, &wid, t.shift(1), NOW, TZ).unwrap();
                let e = ease_session(&c, &s.id, false, NOW + 1).unwrap();
                let SessionKind::Workout { workout_kind: k } = e.kind else { panic!("{cat:?}") };
                assert!(e.target_tss <= s.target_tss, "{cat:?} {min}: {} > {}", e.target_tss, s.target_tss);
                let max = category_kind(cat).map_or(kind_rank(WorkoutKind::Endurance), kind_rank);
                assert!(kind_rank(k) <= max, "{cat:?} {min} min → {k:?}");
                if cat == crate::library::Category::Recovery {
                    assert_eq!(k, WorkoutKind::Recovery, "a recovery ride stays a recovery ride");
                }
                let u = ease_session(&c, &s.id, true, NOW + 2).unwrap();
                assert_eq!((u.kind, u.duration_min, u.target_tss), (s.kind.clone(), s.duration_min, s.target_tss));
            }
        }
    }

    #[test]
    fn can_ease_uses_the_library_category() {
        let c = db();
        let t = today();
        lib_workout(&c, "REC", crate::library::Category::Recovery, 30, 0.5);
        lib_workout(&c, "END", crate::library::Category::Endurance, 30, 0.5);
        let mut a = schedule(&c, "REC", t.shift(1), NOW, TZ).unwrap();
        a.intensity = 1;
        storage::put(&c, &a).unwrap();
        let mut b = schedule(&c, "END", t.shift(1), NOW, TZ).unwrap();
        b.intensity = 1;
        storage::put(&c, &b).unwrap();
        let cal = calendar(&c, t, t.shift(2), NOW, TZ).unwrap();
        let st = |id: &str| cal.states.iter().find(|s| s.id == id).unwrap().can_ease;
        assert!(!st(&a.id), "a recovery workout at intensity 1 can't get easier");
        assert!(st(&b.id));
        let v = serde_json::to_value(&cal.states[0]).unwrap();
        assert!(v.get("canEase").is_some());
    }

    #[test]
    fn no_moves_or_new_sessions_in_the_past() {
        let mut c = db();
        let t = today();
        let p = create(&mut c, plan_request(t.shift(1), 4), NOW, TZ).unwrap();
        let s = plan_sessions(&c, &p.id).remove(0);
        let e = move_session(&c, &s.id, t.shift(-1), NOW + 1, TZ).unwrap_err();
        assert!(e.contains("past"), "{e}");
        assert_eq!(get_session(&c, &s.id).unwrap().date, s.date, "unchanged");
        assert!(move_session(&c, &s.id, t, NOW + 2, TZ).is_ok(), "today is fine");
        lib_workout(&c, "W", crate::library::Category::Endurance, 30, 0.5);
        assert!(schedule(&c, "W", t.shift(-3), NOW, TZ).unwrap_err().contains("past"));
        assert!(schedule(&c, "W", t, NOW, TZ).is_ok());
    }

    #[test]
    fn scheduling_into_the_plan_changes_nothing_else() {
        let mut c = db();
        let mon = today().week_start().shift(7);
        let p = create(&mut c, plan_request(mon, 8), NOW, TZ).unwrap();
        lib_workout(&c, "W", crate::library::Category::Endurance, 90, 0.65);
        let s = schedule(&c, "W", mon, NOW + 1, TZ).unwrap();
        assert!(s.plan_id.is_none() && s.asked_tss.is_none());
        assert!(plan_sessions(&c, &p.id).iter().all(|x| x.updated_at == NOW));
        // the goal cards
        assert_eq!(plan_goal_focus(PlanStyle::Polarized).len(), 8);
    }

    // -----------------------------------------------------------------------
    // Rolling availability (D-37)

    /// A plan started this Monday (Tue 60, Thu 75, Sat 90, Sun 120 min); today is Saturday.
    fn week_plan(c: &mut Connection) -> Plan {
        let mon = today().week_start();
        create(c, plan_request(mon, 6), NOW - 5 * 86_400_000, TZ).unwrap()
    }

    #[test]
    fn availability_window_shows_the_next_seven_days() {
        let mut c = db();
        let t = today();
        let w = availability_window_view(&c, NOW, TZ).unwrap();
        assert!(!w.has_plan && w.weeks.is_empty());
        assert_eq!(w.days.len(), 7);
        assert!(w.days.iter().all(|d| d.usual.is_none() && !d.slot.is_ride()));
        let p = week_plan(&mut c);
        let w = availability_window_view(&c, NOW, TZ).unwrap();
        assert!(w.has_plan);
        assert_eq!(w.today, t);
        assert_eq!(w.days[0].date, t);
        assert_eq!(w.days[6].date, t.shift(6));
        assert_eq!(w.weeks.len(), 2);
        for d in &w.days {
            assert_eq!(Some(d.slot), d.usual);
            assert_eq!(d.slot, p.slot_on(d.date));
            assert!(!d.overridden);
            assert!(d.sessions.iter().all(|s| s.session.date == d.date && s.state.id == s.session.id));
        }
        assert_eq!(w.days[0].sessions.len(), 1, "Saturday's ride");
        let json = serde_json::to_value(&w).unwrap();
        assert!(json["days"][0]["sessions"][0].get("state").is_some());
        assert!(json["days"][0]["sessions"][0].get("durationMin").is_some());
    }

    #[test]
    fn availability_set_refuses_dates_outside_the_window() {
        let mut c = db();
        let t = today();
        week_plan(&mut c);
        for d in [t.shift(-1), t.shift(7)] {
            let e = set_availability(&mut c, &[DayAvailability { date: d, slot: slot(60) }], NOW, TZ).unwrap_err();
            assert!(e.contains("next 7 days"), "{e}");
        }
        assert!(overrides_between(&c, t.shift(-7), t.shift(14)).unwrap().is_empty());
        // Minutes are cleaned to 15-min steps.
        set_availability(&mut c, &[DayAvailability { date: t.shift(3), slot: slot(52) }], NOW, TZ).unwrap();
        assert_eq!(overrides_between(&c, t, t.shift(6)).unwrap()[0].slot.minutes, 45);
    }

    #[test]
    fn add_group_rejects_past_and_bad_length() {
        let c = db();
        let t = today();
        assert!(add_group(&c, "x", t.shift(-1), 120, GroupFeel::Easy, NOW, TZ).is_err());
        assert!(add_group(&c, "x", t, 20, GroupFeel::Easy, NOW, TZ).is_err());
        assert!(add_group(&c, "x", t, 601, GroupFeel::Easy, NOW, TZ).is_err());
        assert!(add_group(&c, "x", t, 30, GroupFeel::Easy, NOW, TZ).is_ok());
        assert!(storage::list::<PlannedSession>(&c).unwrap().len() == 1);
    }

    #[test]
    fn group_ride_has_no_workout() {
        let c = db();
        let r = add_group(&c, "x", today(), 90, GroupFeel::Steady, NOW, TZ).unwrap();
        assert_eq!(session_workout(&c, &r.id).unwrap_err(), "Group rides have no workout to ride");
    }


    // -----------------------------------------------------------------------
    // The automatic plan (D-34)

    /// The plan's rides.
    fn live(c: &Connection, p: &Plan) -> Vec<PlannedSession> {
        plan_sessions(c, &p.id).into_iter().filter(|s| !s.is_strength()).collect()
    }

    #[test]
    fn adapt_settles_and_follows_the_days_off() {
        let mut c = db();
        assert!(!adapt(&mut c, NOW, TZ).unwrap(), "no plan");
        let t = today();
        let p = week_plan(&mut c);
        adapt(&mut c, NOW, TZ).unwrap();
        let before = live(&c, &p);
        assert!(!adapt(&mut c, NOW + 1, TZ).unwrap(), "nothing left to change");
        assert_eq!(live(&c, &p), before);
        // Sunday off: its session goes, and comes back with the day.
        let sun = t.shift(1);
        assert!(before.iter().any(|s| s.date == sun));
        set_availability(&mut c, &[DayAvailability { date: sun, slot: slot(0) }], NOW + 2, TZ).unwrap();
        assert!(adapt(&mut c, NOW + 2, TZ).unwrap());
        assert!(live(&c, &p).iter().all(|s| s.date != sun));
        let usual = usual_slot(Some(&p), sun).unwrap();
        set_availability(&mut c, &[DayAvailability { date: sun, slot: usual }], NOW + 3, TZ).unwrap();
        adapt(&mut c, NOW + 3, TZ).unwrap();
        let back: Vec<PlannedSession> = live(&c, &p).into_iter().filter(|s| s.date == sun).collect();
        assert_eq!(back.len(), 1);
        assert!(back[0].workout.is_some());
        assert!(!adapt(&mut c, NOW + 4, TZ).unwrap());
    }

    #[test]
    fn a_moved_session_stays_until_reset() {
        let mut c = db();
        let t = today();
        let p = week_plan(&mut c);
        adapt(&mut c, NOW, TZ).unwrap();
        let s = live(&c, &p).into_iter().find(|s| s.date == t.shift(1)).unwrap();
        // Onto Monday, a day off.
        let mon = t.shift(2);
        move_session(&c, &s.id, mon, NOW + 1, TZ).unwrap();
        adapt(&mut c, NOW + 1, TZ).unwrap();
        adapt(&mut c, NOW + 2, TZ).unwrap();
        let m = get_session(&c, &s.id).unwrap();
        assert_eq!((m.date, m.pinned, &m.workout), (mon, true, &s.workout));
        // A change the plan makes never beats the rider's, whatever the clocks say (D-09).
        assert!(live(&c, &p).iter().filter(|x| x.id != s.id).all(|x| x.updated_at < m.updated_at));
        reset_session(&c, &s.id, NOW + 3).unwrap();
        adapt(&mut c, NOW + 3, TZ).unwrap();
        assert!(live(&c, &p).iter().all(|s| s.date != mon));
        assert!(live(&c, &p).iter().any(|s| s.date == t.shift(1)));
        // Reset week does it for every touched session of the next 7 days.
        let v: Vec<PlannedSession> = live(&c, &p).into_iter().filter(|s| s.date >= t && s.date <= t.shift(6)).collect();
        skip_session(&c, &v[0].id, true, NOW + 4).unwrap();
        ease_session(&c, &v[1].id, false, NOW + 4).unwrap();
        adapt(&mut c, NOW + 4, TZ).unwrap();
        assert_eq!(reset_week(&mut c, NOW + 5, TZ).unwrap(), 2);
        adapt(&mut c, NOW + 5, TZ).unwrap();
        assert!(live(&c, &p).iter().filter(|s| s.date >= t).all(|s| !s.pinned && !s.skipped && s.eased_from.is_none()));
        // Sessions added by hand are the rider's.
        storage::put(&c, &session("M", t.shift(3), None, endurance())).unwrap();
        assert!(reset_session(&c, "M", NOW).is_err());
        assert_eq!(reset_week(&mut c, NOW + 6, TZ).unwrap(), 0);
    }

    #[test]
    fn a_group_ride_takes_its_day() {
        let mut c = db();
        let t = today();
        let p = week_plan(&mut c);
        let sun = t.shift(1);
        let g = add_group(&c, "  ", sun, 180, GroupFeel::Hard, NOW, TZ).unwrap();
        assert_eq!((g.title.as_str(), g.plan_id.clone()), ("Group ride", None));
        adapt(&mut c, NOW, TZ).unwrap();
        assert!(live(&c, &p).iter().all(|s| s.date != sun));
        assert!(get_session(&c, &g.id).is_ok());
        assert!(session_workout(&c, &g.id).is_err());
    }

    #[test]
    fn a_new_usual_week() {
        let mut c = db();
        let t = today();
        let p = week_plan(&mut c);
        adapt(&mut c, NOW, TZ).unwrap();
        let p = get_plan(&c, &p.id).unwrap();
        let before = live(&c, &p);
        let from = t.shift(2);
        let mut grid = p.request.grid;
        grid[5] = slot(0);
        grid[2] = slot(60);
        let w = regrid_preview(&c, &p.id, grid, None, from, NOW, TZ).unwrap();
        assert!(!w.is_empty() && w[0].start.shift(6) >= from);
        assert_eq!((live(&c, &p), get_plan(&c, &p.id).unwrap()), (before, p.clone()), "a preview writes nothing");
        let n = regrid_apply(&mut c, &p.id, grid, None, from, NOW + 1, TZ).unwrap();
        assert_eq!(n.request.grid, grid);
        assert_eq!(n.grid_changes.last().unwrap().from, from);
        assert!(live(&c, &p).iter().filter(|s| s.date >= from).all(|s| s.date.weekday() != 5));
        assert!(live(&c, &p).iter().any(|s| s.date.weekday() == 2));
        for day in [t.shift(-1), t.shift(400)] {
            assert!(regrid_preview(&c, &p.id, grid, None, day, NOW, TZ).is_err());
        }
        let none = [slot(0); 7];
        assert!(regrid_apply(&mut c, &p.id, none, None, from, NOW + 2, TZ).is_err());
        assert_eq!(get_plan(&c, &p.id).unwrap(), n, "a refused change leaves the plan");
    }

    #[test]
    fn races_can_be_added_and_removed() {
        use velo_core::plan::{EventKind, Priority};
        let mut c = db();
        let t = today();
        let p = week_plan(&mut c);
        adapt(&mut c, NOW, TZ).unwrap();
        let race = |k: i32, name: &str, priority| PlanEvent { date: t.shift(k), name: Some(name.into()), kind: EventKind::Crit, priority };
        let n = set_events(&mut c, &p.id, vec![race(70, "Main", Priority::A), race(36, "Small", Priority::C)], NOW + 1, TZ).unwrap();
        assert_eq!(n.name, "Main + 1 race");
        assert!(n.weeks.len() > p.weeks.len(), "the plan runs to the last race");
        let mut events: Vec<String> = live(&c, &p).into_iter().filter(|s| s.kind == SessionKind::Event).map(|s| s.title).collect();
        events.sort();
        assert_eq!(events, ["Main", "Small"]);
        assert!(!adapt(&mut c, NOW + 2, TZ).unwrap());
        let e = live(&c, &p).into_iter().find(|s| s.kind == SessionKind::Event).unwrap();
        assert!(move_session(&c, &e.id, t.shift(5), NOW, TZ).is_err(), "a race moves with its date");
        assert!(set_events(&mut c, &p.id, vec![race(-1, "Gone", Priority::A)], NOW, TZ).is_err());
        assert!(set_events(&mut c, &p.id, vec![race(600, "Far", Priority::A)], NOW, TZ).is_err());
        assert_eq!(get_plan(&c, &p.id).unwrap(), n);
        set_events(&mut c, &p.id, vec![], NOW + 3, TZ).unwrap();
        assert!(live(&c, &p).iter().all(|s| s.kind != SessionKind::Event));
    }

    // ---- strength (D-63) ----

    fn strength(c: &Connection) -> Vec<PlannedSession> {
        let mut v: Vec<_> = storage::list::<PlannedSession>(c).unwrap().into_iter().filter(|s| s.is_strength()).collect();
        v.sort_by_key(|s| (s.date, s.id.clone()));
        v
    }

    fn rides_of(c: &Connection, plan_id: &str) -> Vec<PlannedSession> {
        let mut v: Vec<_> = plan_sessions(c, plan_id).into_iter().filter(|s| !s.is_strength()).collect();
        v.sort_by_key(|s| (s.date, s.id.clone()));
        v
    }

    /// The session's recording on the watch.
    fn gym(id: &str, s: &PlannedSession) -> Activity {
        let mut a = activity(id, Sport::Strength, Source::Garmin, s.date.start_ms(TZ) + 18 * 3_600_000);
        a.moving_s = s.duration_min * 60;
        a.workout_name = Some(s.title.clone());
        a
    }

    fn set_strength(c: &Connection, on: bool) {
        let profile = TrainingProfile { strength: on, ..Default::default() };
        storage::put(c, &settings::TrainingSettings { updated_at: 1, profile }).unwrap();
    }

    fn legs(s: &PlannedSession) -> bool {
        matches!(&s.kind, SessionKind::Strength { session, .. } if session.is_legs())
    }

    /// Sets and target of the squat of a legs session.
    fn squat(s: &PlannedSession) -> (u8, velo_core::strength::Work) {
        let SessionKind::Strength { exercises, .. } = &s.kind else { panic!("not strength") };
        (exercises[3].sets, exercises[3].work)
    }

    #[test]
    fn adapt_places_strength_and_is_stable() {
        let mut c = db();
        let p = create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        assert!(adapt(&mut c, NOW, TZ).unwrap());
        let s = strength(&c);
        assert!(s.iter().any(legs) && s.iter().any(|x| !legs(x)));
        assert!(s.iter().all(|x| x.date >= today() && x.plan_id.as_deref() == Some(p.id.as_str())));
        assert!(!adapt(&mut c, NOW + 1, TZ).unwrap());
    }

    #[test]
    fn rides_are_the_same_with_strength_on_and_off() {
        let mut c = db();
        let p = create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        set_strength(&c, false);
        adapt(&mut c, NOW, TZ).unwrap();
        assert!(strength(&c).is_empty());
        let (rides, weeks) = (rides_of(&c, &p.id), get_plan(&c, &p.id).unwrap().weeks);
        set_strength(&c, true);
        assert!(adapt(&mut c, NOW, TZ).unwrap());
        assert!(!strength(&c).is_empty());
        assert_eq!((rides_of(&c, &p.id), get_plan(&c, &p.id).unwrap().weeks), (rides, weeks));
        // Off again: gone.
        set_strength(&c, false);
        adapt(&mut c, NOW, TZ).unwrap();
        assert!(strength(&c).is_empty());
    }

    #[test]
    fn strength_load_leaves_the_rides_alone() {
        let run = |with: bool| {
            let mut c = db();
            let p = create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
            adapt(&mut c, NOW, TZ).unwrap();
            for k in 0..6 {
                let d = today().shift(k);
                let mut r = ride(&format!("R{k}"), d, None);
                r.tss = Some(60.0);
                storage::put(&c, &r).unwrap();
                if with {
                    let mut g = activity(&format!("G{k}"), Sport::Strength, Source::Garmin, d.start_ms(TZ) + 18 * 3_600_000);
                    g.tss = None;
                    g.analysis.get_or_insert_with(Default::default).hr_tss = Some(150.0);
                    storage::put(&c, &g).unwrap();
                }
            }
            let now = today().shift(6).start_ms(TZ) + 8 * 3_600_000;
            adapt(&mut c, now, TZ).unwrap();
            let p = get_plan(&c, &p.id).unwrap();
            let signals: Vec<_> = today_view(&c, now, TZ).unwrap().sessions.into_iter().filter(|s| !s.session.is_strength()).map(|s| s.signals).collect();
            let rides: Vec<_> = rides_of(&c, &p.id).into_iter().map(|s| (s.date, s.title, s.target_tss, s.eased_from.is_some())).collect();
            (rides, p.weeks, p.anchor, signals, current_load(&storage::list::<Activity>(&c).unwrap(), TZ, today().shift(6)))
        };
        assert_eq!(run(true), run(false));
    }

    #[test]
    fn a_new_plan_keeps_done_strength() {
        let mut c = db();
        create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        adapt(&mut c, NOW, TZ).unwrap();
        let first: Vec<_> = strength(&c).into_iter().filter(legs).take(2).collect();
        assert_eq!(squat(&first[0]), (2, velo_core::strength::Work::Reps(8)));
        for (i, s) in first.iter().enumerate() {
            storage::put(&c, &gym(&format!("G{i}"), s)).unwrap();
        }
        let later = first[1].date;
        let now = later.start_ms(TZ) + 20 * 3_600_000;
        create(&mut c, plan_request(later, 6), now, TZ).unwrap();
        adapt(&mut c, now, TZ).unwrap();
        let all = strength(&c);
        for s in &first {
            assert!(all.iter().any(|x| x.id == s.id), "done ones stay");
        }
        let next = all.iter().find(|s| legs(s) && s.date > later).unwrap();
        assert_eq!(squat(next).1, velo_core::strength::Work::Reps(10), "progress is kept");
        let week = |d: Day| all.iter().filter(|s| legs(s) && s.date.week_start() == d.week_start()).count();
        assert!(week(later) <= 2);
    }

    #[test]
    fn counting_checks_the_sport() {
        let mut c = db();
        create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        adapt(&mut c, NOW, TZ).unwrap();
        let s = strength(&c).into_iter().find(legs).unwrap();
        storage::put(&c, &ride("R", s.date, None)).unwrap();
        let short = Activity { moving_s: 600, workout_name: None, ..gym("G", &s) };
        storage::put(&c, &short).unwrap();
        assert!(count_ride(&c, &s.id, "R", NOW + 1).unwrap_err().contains("strength workout"));
        assert_eq!(count_ride(&c, &s.id, "G", NOW + 1).unwrap().activity_id.as_deref(), Some("G"));
        storage::put(&c, &session("E", s.date, None, endurance())).unwrap();
        assert!(count_ride(&c, "E", "G", NOW + 1).is_err());
    }

    #[test]
    fn feedback_only_on_done_strength() {
        let mut c = db();
        create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        adapt(&mut c, NOW, TZ).unwrap();
        let s = strength(&c).into_iter().find(legs).unwrap();
        let now = s.date.start_ms(TZ) + 20 * 3_600_000;
        assert!(strength_feedback(&c, &s.id, Some(Feedback::TooEasy), now, TZ).is_err(), "not done yet");
        storage::put(&c, &gym("G", &s)).unwrap();
        assert_eq!(strength_feedback(&c, &s.id, Some(Feedback::TooEasy), now, TZ).unwrap().feedback, Some(Feedback::TooEasy));
        adapt(&mut c, now, TZ).unwrap();
        let next = strength(&c).into_iter().find(|x| legs(x) && x.date > s.date).unwrap();
        assert_eq!(squat(&next).1, velo_core::strength::Work::Reps(10));
        assert_eq!(strength_feedback(&c, &s.id, None, now, TZ).unwrap().feedback, None);
        storage::put(&c, &session("E", today(), None, endurance())).unwrap();
        assert!(strength_feedback(&c, "E", Some(Feedback::TooEasy), now, TZ).is_err());
    }

    #[test]
    fn strength_has_no_easier() {
        let mut c = db();
        create(&mut c, plan_request(today(), 6), NOW, TZ).unwrap();
        adapt(&mut c, NOW, TZ).unwrap();
        let s = strength(&c).remove(0);
        assert!(ease_session(&c, &s.id, false, NOW + 1).is_err());
        assert_eq!(get_session(&c, &s.id).unwrap(), s);
    }

    #[test]
    fn today_offers_strength_recordings_and_skips_strength_as_next() {
        let c = db();
        let kind = SessionKind::Strength { session: velo_core::strength::StrengthSession::Legs, exercises: vec![] };
        storage::put(&c, &session("legs", today().shift(1), None, kind)).unwrap();
        storage::put(&c, &session("E", today().shift(2), None, endurance())).unwrap();
        let mut g = activity("G", Sport::Strength, Source::Garmin, NOW);
        g.moving_s = 900;
        storage::put(&c, &g).unwrap();
        let t = today_view(&c, NOW, TZ).unwrap();
        assert_eq!(t.next.map(|s| s.id).as_deref(), Some("E"));
        assert_eq!(t.unmatched_rides.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["G"]);
    }
}
