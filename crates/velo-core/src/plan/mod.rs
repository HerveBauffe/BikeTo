//! Training plans (D-34, D-35). Pure, no I/O,
//! deterministic: "today", the UTC offset and every id are passed in.
//!
//! - [`generate`]: the wizard's request → weeks with phases and TSS targets, and the
//!   planned sessions (with embedded generated workouts).
//! - [`session_states`]: done / skipped / missed / today / planned, matched on the fly.
//! - [`ease`] / [`undo_ease`]: today's "Easier" action.
//! - [`replan`]: the rest of the plan re-laid out around what was ridden, the time
//!   available and the sessions the rider fixed (D-34).
//! - [`signals`]: training-derived flags; [`fatigue`] is what makes the plan ease today.
//! - [`projection`]: CTL/ATL/TSB continued with the planned load.
//! - [`export_names`]: `.zwo` file names for the plan export.
//!
//! Our own periodisation; the key-day scoring and the week fitting follow the ideas of Apex-Velo-Lab `js/velo-block-planner.js` (MIT, credited in NOTICE) with our
//! numbers. zwo-workout-builder contributed ideas only (D-05).

use serde::{Deserialize, Serialize};

use crate::analytics::day::Day;
use crate::generator::WorkoutKind;
use crate::profile::Goal;
use crate::strength::{Feedback, PlannedExercise, StrengthSession};
use crate::workout::Workout;

mod actions;
mod availability;
mod export;
mod generate;
mod load;
mod matching;
mod moves;
mod projection;
mod replan;
mod resemble;
mod signals;

pub use availability::{Availability, WINDOW_DAYS, override_on, slot_in_force};
pub use actions::{MIN_SHORT_MIN, can_ease, can_shorten, shorten, ease, ease_base, ease_from_kind, kind_rank, undo_ease};
pub use export::export_names;
pub use generate::{
    CurrentLoad, best_weekly_tss, GenInput, GoalFocus, KeyDays, PlanDraft, choose_key_days, generate, goal_focus,
    goal_focus_all, recent_zones, ramp_ftp, ramp_test, rest_policy,
};
pub use matching::session_states;
pub use moves::{DayOption, MoveDay, day_options};
pub use resemble::resembles;
pub use projection::projection;
pub use replan::{Replan, ReplanInput, last_day, replan, with_grid};
pub use signals::{Signal, SignalInput, SignalKind, expected_rpe, fatigue, signals};

/// Plan weeks allowed in "Number of weeks" mode, and for an event plan (from the
/// start's week to the event's week inclusive).
pub const WEEKS_RANGE: (u32, u32) = (4, 24);
pub const EVENT_WEEKS_RANGE: (u32, u32) = (3, 52);
/// Longest day slot (min); slots use 15-min steps.
pub const MAX_SLOT_MIN: u32 = 360;

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// `plan/{id}`: at most one live plan (D-48: plans are deleted, never archived).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    pub created_at: i64,
    /// "Raise FTP · 8 weeks" or the event name.
    pub name: String,
    /// What the wizard asked (kept to show and regenerate).
    pub request: PlanRequest,
    pub weeks: Vec<PlanWeek>,
    /// Week-grid history ([`with_grid`]), oldest first: each entry's grid is in force from
    /// its `from` day on. The first entry (from the plan's first Monday) keeps the grid the
    /// plan was created with; `request.grid` is always the latest one. Empty when the grid
    /// never changed.
    #[serde(default)]
    pub grid_changes: Vec<GridChange>,
    /// The plan as it stood when the current week began ([`PlanAnchor`]). `None` in older
    /// plans and before the first replan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<PlanAnchor>,
}

/// What the plan looked like when a week began, frozen for that week (D-35, D-34): recovery
/// weeks move at most one week from where it put them, and the rider's real Form % is
/// compared with the projected one to bring the next one forward or push it back. Replans
/// the same week see the same anchor, so they change nothing by themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanAnchor {
    /// Monday of the week it was frozen in.
    pub week_start: Day,
    /// Every week's phase, in order.
    pub phases: Vec<Phase>,
    /// Projected Form % going into each day of that week, Monday first.
    pub form_pct: [f64; 7],
    /// The rider was more tired than projected on some day of that week: it holds until
    /// the week ends, so next week's type does not flip back the day after.
    #[serde(default)]
    pub tired: bool,
    /// Likewise for clearly fresher (`tired` wins when both fired).
    #[serde(default)]
    pub fresh: bool,
    /// The week, a loading one, rode 65 % of its asked load or less on some replan of it:
    /// it counts as the block's recovery week until the week ends (D-53).
    #[serde(default)]
    pub light: bool,
}

impl Plan {
    /// The plan week starting on `day`'s Monday, when the plan covers it.
    pub fn week_of(&self, day: Day) -> Option<&PlanWeek> {
        let ws = day.week_start();
        self.weeks.iter().find(|w| w.start == ws)
    }

    /// The week grid in force on `day` (see [`Plan::grid_changes`]).
    pub fn grid_on(&self, day: Day) -> &[DaySlot; 7] {
        self.grid_changes
            .iter()
            .rev()
            .find(|c| c.from <= day)
            .map_or(&self.request.grid, |c| &c.grid)
    }

    /// The day slot in force on `day`.
    pub fn slot_on(&self, day: Day) -> DaySlot {
        self.grid_on(day)[day.weekday() as usize]
    }
}

/// One week-grid change: `grid` applies from `from` on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridChange {
    pub from: Day,
    pub grid: [DaySlot; 7],
}

/// The wizard's answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    /// First day of the plan (any weekday; week 1 is the ISO week containing it).
    pub start: Day,
    pub length: PlanLength,
    pub goal: Goal,
    pub style: PlanStyle,
    /// Ramp test in week 1 and in the last week.
    pub ftp_tests: bool,
    /// Monday..Sunday.
    pub grid: [DaySlot; 7],
    pub seed: u64,
    /// "How much you ride now" (h/week), from the wizard: the generator starts from at
    /// least `current_hours × 52` TSS a week. `None`: from the app's data.
    #[serde(default)]
    pub current_hours: Option<f64>,
    /// Minimum rest days per plan week (1–3; days the grid marks Rest count). `None`:
    /// Auto from the rider's experience ([`rest_policy`], D-53).
    #[serde(default)]
    pub rest_days: Option<u8>,
    /// The races the plan trains for (D-61), any order. Empty: `length` alone decides (an
    /// older event plan has its one race there).
    #[serde(default)]
    pub events: Vec<PlanEvent>,
}

impl PlanRequest {
    /// The races, by date (one a day): `events`, else the event of `length`.
    pub fn targets(&self) -> Vec<PlanEvent> {
        let mut v = self.events.clone();
        if let (true, PlanLength::Event { date, name }) = (v.is_empty(), &self.length) {
            v.push(PlanEvent {
                date: *date,
                name: name.clone(),
                kind: EventKind::RoadRace,
                priority: Priority::A,
            });
        }
        v.sort_by_key(|e| (e.date, e.priority));
        v.dedup_by_key(|e| e.date);
        v
    }
}

/// A race or event the plan trains for (D-61).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEvent {
    pub date: Day,
    #[serde(default)]
    pub name: Option<String>,
    pub kind: EventKind,
    pub priority: Priority,
}

impl PlanEvent {
    fn clean_name(&self) -> Option<&str> {
        self.name.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    /// Its name, or "Event".
    pub fn title(&self) -> String {
        self.clean_name().unwrap_or("Event").to_string()
    }
}

/// What a race asks for: it picks the key sessions that train for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Climb,
    TimeTrial,
    Crit,
    RoadRace,
    LongRide,
    Gravel,
}

impl EventKind {
    /// Key sessions for this race in a loading phase, in rotation.
    fn key_kinds(self, phase: Phase) -> &'static [WorkoutKind] {
        use WorkoutKind::*;
        match (self, phase) {
            // Long steady climbing, then the punch on top of it.
            (EventKind::Climb, Phase::Base) => &[SweetSpot, Tempo],
            (EventKind::Climb, Phase::Build) => &[Threshold, SweetSpot],
            (EventKind::Climb, _) => &[Threshold, Vo2max],
            // Endurance and tempo, then long work at race power.
            (EventKind::TimeTrial, Phase::Base) => &[Tempo, SweetSpot],
            (EventKind::TimeTrial, Phase::Build) => &[Threshold, Tempo],
            (EventKind::TimeTrial, _) => &[Threshold, SweetSpot],
            // Short surges.
            (EventKind::Crit, Phase::Base) => &[Vo2max, Anaerobic],
            (EventKind::Crit, Phase::Build) => &[Anaerobic, Vo2max],
            (EventKind::Crit, _) => &[Anaerobic, Mixed],
            (EventKind::RoadRace, Phase::Base) => &[SweetSpot, Vo2max],
            (EventKind::RoadRace, Phase::Build) => &[Threshold, Vo2max],
            (EventKind::RoadRace, _) => &[Vo2max, Mixed],
            (EventKind::LongRide, Phase::Base) => &[Tempo],
            (EventKind::LongRide, Phase::Build) => &[SweetSpot, Tempo],
            (EventKind::LongRide, _) => &[SweetSpot, Threshold],
            (EventKind::Gravel, Phase::Base) => &[Tempo, SweetSpot],
            (EventKind::Gravel, Phase::Build) => &[Threshold, Mixed],
            (EventKind::Gravel, _) => &[Mixed, Vo2max],
        }
    }

    /// Won on sustained power: the long ride carries tempo.
    fn steady(self) -> bool {
        matches!(self, EventKind::TimeTrial | EventKind::LongRide | EventKind::Gravel)
    }

    /// The training goal whose workout formats suit this race.
    fn goal(self) -> Goal {
        match self {
            EventKind::Climb => Goal::Climbing,
            EventKind::TimeTrial => Goal::TimeTrial,
            EventKind::Crit => Goal::Crits,
            EventKind::RoadRace => Goal::GeneralFitness,
            EventKind::LongRide => Goal::LongRides,
            EventKind::Gravel => Goal::GravelMtb,
        }
    }
}

/// How much a race matters (A sorts first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    A,
    B,
    C,
}

impl Priority {
    /// Share of the key sessions.
    fn weight(self) -> f64 {
        match self {
            Priority::A => 4.0,
            Priority::B => 2.0,
            Priority::C => 1.0,
        }
    }

    /// Around the race: `((days, duration factor) lighter before, days without a hard ride
    /// before, easy days after)`.
    pub(crate) fn window(self) -> ((i32, f64), i32, i32) {
        match self {
            Priority::A => ((9, 0.6), 3, 3),
            Priority::B => ((4, 0.7), 2, 2),
            Priority::C => ((2, 0.8), 2, 1),
        }
    }
}

/// `{kind:"weeks", weeks}` or `{kind:"event", date, name}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlanLength {
    Weeks {
        weeks: u32,
    },
    Event {
        date: Day,
        #[serde(default)]
        name: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanStyle {
    Polarized,
    SweetSpot,
}

/// One weekday of the week grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySlot {
    pub ride: bool,
    /// 15-min steps, 0..=360.
    pub minutes: u32,
}

impl DaySlot {
    /// A ride day with some time (minutes clamped to [`MAX_SLOT_MIN`]).
    pub fn is_ride(&self) -> bool {
        self.ride && self.minutes > 0
    }

    pub fn min(&self) -> u32 {
        if self.ride {
            self.minutes.min(MAX_SLOT_MIN)
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanWeek {
    /// 1-based.
    pub index: u32,
    /// Monday.
    pub start: Day,
    pub phase: Phase,
    pub target_tss: f64,
    /// Planned riding time (min).
    pub target_min: u32,
    /// The week's load target as the plan set it (D-53), before what was ridden rewrote its
    /// sessions; a past loading week's is what the next one steps from. `None` in older plans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_tss: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Base,
    Build,
    Peak,
    Recovery,
    Taper,
}

/// `session/{id}`: one planned session (a move edits one record).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedSession {
    pub id: String,
    pub updated_at: i64,
    #[serde(default)]
    pub deleted: bool,
    /// `None` = scheduled by hand from the library or the calendar.
    pub plan_id: Option<String>,
    pub date: Day,
    /// The generator's date (shows "moved from Tue").
    pub planned_date: Day,
    pub role: Role,
    pub kind: SessionKind,
    pub title: String,
    pub duration_min: u32,
    pub target_tss: f64,
    /// Generator intensity 1..=5.
    pub intensity: u8,
    /// Embedded generated workout (workout, ftpTest); `None` for library and event
    /// sessions. Stored in its neutral form (D-46).
    #[serde(default)]
    pub workout: Option<Workout>,
    /// Generator format, to regenerate the same shape.
    #[serde(default)]
    pub format_id: Option<String>,
    #[serde(default)]
    pub skipped: bool,
    /// Set when ridden from the session (explicit link).
    #[serde(default)]
    pub activity_id: Option<String>,
    /// Set by Easier / Ease; Undo restores it.
    #[serde(default)]
    pub eased_from: Option<EasedFrom>,
    /// The rider moved or changed it: the plan leaves it alone until Reset (D-47).
    #[serde(default)]
    pub pinned: bool,
    /// Why the plan eased it by itself (`eased_from` holds what it was, D-34).
    #[serde(default)]
    pub auto_note: Option<String>,
    /// The race this key session trains for (D-61).
    #[serde(default)]
    pub for_event: Option<String>,
    /// The TSS the plan asked the generator for; `target_tss` is the workout's own.
    /// `None` on sessions made by hand or before the plan was automatic.
    #[serde(default)]
    pub asked_tss: Option<f64>,
    /// Activity ids this session must not match ("Not this ride").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    /// The rider's word on a done strength session (D-63).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<Feedback>,
}

/// Fixed by the rider: skipped, manual, moved or changed (D-34). Replan leaves it alone.
pub(crate) fn fixed(s: &PlannedSession) -> bool {
    s.skipped || s.plan_id.is_none() || s.pinned || changed_before_auto(s)
}

/// Moved or eased before plans were automatic, when nothing recorded it as fixed.
fn changed_before_auto(s: &PlannedSession) -> bool {
    s.asked_tss.is_none() && (s.date != s.planned_date || s.eased_from.is_some())
}

impl PlannedSession {
    /// Key, long, test or event (for the spacing of hard days). A session eased down
    /// to an easy kind no longer counts as hard.
    pub fn is_hard(&self) -> bool {
        let hard_role = matches!(self.role, Role::Key | Role::Long | Role::Test | Role::Event);
        let eased_easy = self.eased_from.is_some()
            && matches!(
                self.kind,
                SessionKind::Workout {
                    workout_kind: WorkoutKind::Endurance | WorkoutKind::Recovery
                }
            );
        hard_role && !eased_easy
    }

    /// A strength session (D-63), which the ride planner never looks at.
    pub fn is_strength(&self) -> bool {
        matches!(self.kind, SessionKind::Strength { .. })
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Key,
    Long,
    Easy,
    Recovery,
    Test,
    Event,
    Strength,
}

/// `{type:"workout", workoutKind}` | `{type:"library", workoutId}` | `{type:"ftpTest"}`
/// | `{type:"event"}` | `{type:"groupRide", feel}` | `{type:"strength", session, exercises}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SessionKind {
    Workout {
        #[serde(rename = "workoutKind")]
        workout_kind: WorkoutKind,
    },
    Library {
        #[serde(rename = "workoutId")]
        workout_id: String,
    },
    FtpTest,
    Event,
    /// An outdoor group ride added by hand (D-56): no workout, never pushed to Garmin.
    GroupRide {
        feel: GroupFeel,
    },
    /// Done on the watch, on top of the day's ride (D-63).
    Strength {
        session: StrengthSession,
        exercises: Vec<PlannedExercise>,
    },
}

/// How hard a group ride is expected to feel (D-56).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupFeel {
    Easy,
    Steady,
    Hard,
}

/// Intensity factor assumed for a group ride of each feel (D-56).
pub const GROUP_IF: [(GroupFeel, f64); 3] = [
    (GroupFeel::Easy, 0.60),
    (GroupFeel::Steady, 0.70),
    (GroupFeel::Hard, 0.80),
];

/// A hand-scheduled group ride (D-56): no plan, no workout. Easy is an easy day,
/// Steady a long one and Hard a key one, so the rest rules see it as they should.
pub fn group_ride(
    id: String,
    now_ms: i64,
    date: Day,
    title: String,
    duration_min: u32,
    feel: GroupFeel,
) -> PlannedSession {
    let if_ = GROUP_IF.iter().find(|(f, _)| *f == feel).map_or(0.7, |(_, v)| *v);
    let (role, intensity) = match feel {
        GroupFeel::Easy => (Role::Easy, 2),
        GroupFeel::Steady => (Role::Long, 3),
        GroupFeel::Hard => (Role::Key, 4),
    };
    PlannedSession {
        id,
        updated_at: now_ms,
        deleted: false,
        plan_id: None,
        date,
        planned_date: date,
        role,
        kind: SessionKind::GroupRide { feel },
        title,
        duration_min,
        target_tss: (tss_at(duration_min, if_) * 10.0).round() / 10.0,
        intensity,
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
    }
}

/// What Easier replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EasedFrom {
    pub kind: SessionKind,
    pub title: String,
    pub target_tss: f64,
    pub intensity: u8,
    #[serde(default)]
    pub workout: Option<Workout>,
    #[serde(default)]
    pub format_id: Option<String>,
    /// The original duration (Easier keeps it, unless no shorter-TSS workout fits it).
    #[serde(default)]
    pub duration_min: Option<u32>,
}

// ---------------------------------------------------------------------------
// Session status (computed)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Done,
    Skipped,
    Missed,
    Today,
    Planned,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub id: String,
    pub status: SessionStatus,
    pub activity_id: Option<String>,
    pub done_tss: Option<f64>,
    /// "Easier" would make it easier (see [`can_ease`]). For a library session
    /// src-tauri recomputes it with the library workout's category.
    #[serde(default)]
    pub can_ease: bool,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a plan can't be generated. Serialised as its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    NoRideDays,
    TooShort,
    TooLong,
    EventInPast,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PlanError::NoRideDays => "Pick at least one ride day with some time.",
            PlanError::TooShort => {
                "The plan is too short: allow at least 4 weeks, or 3 weeks before an event."
            }
            PlanError::TooLong => "The plan is too long: 24 weeks at most, or 52 up to a race.",
            PlanError::EventInPast => "The event is before the plan's start.",
        })
    }
}

impl std::error::Error for PlanError {}

impl Serialize for PlanError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Round to 15-min steps.
pub(crate) fn round15(min: f64) -> u32 {
    ((min / 15.0).round().max(0.0) as u32) * 15
}

/// TSS of `min` minutes at intensity factor `if_`.
pub(crate) fn tss_at(min: u32, if_: f64) -> f64 {
    min as f64 / 60.0 * if_ * if_ * 100.0
}

/// Whole-session IF band of a workout kind, used to bound a session's TSS for its
/// duration. Not [`WorkoutKind::band`]: that is the main-set power band (VO2max
/// efforts at 106–130 % FTP give a ~0.8 IF session with warm-up and recoveries).
pub fn session_if_band(kind: WorkoutKind) -> (f64, f64) {
    match kind {
        WorkoutKind::Recovery => (0.50, 0.62),
        WorkoutKind::Endurance => (0.55, 0.75),
        WorkoutKind::Tempo => (0.65, 0.83),
        WorkoutKind::SweetSpot => (0.70, 0.88),
        WorkoutKind::Threshold => (0.72, 0.92),
        WorkoutKind::Vo2max => (0.70, 0.90),
        WorkoutKind::Anaerobic => (0.62, 0.86),
        WorkoutKind::Mixed => (0.68, 0.88),
        WorkoutKind::Openers => (0.55, 0.75),
    }
}

#[cfg(test)]
mod tests;
