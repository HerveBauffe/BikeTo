// Typed wrappers around the training-plan commands (D-34, D-35) and pure
// helpers (tested in plan.test.ts). Types mirror
// velo-core/src/plan/*.rs and src-tauri/src/plan.rs (serde camelCase) by hand: keep them
// in sync. Dates are local days "YYYY-MM-DD"; weeks start on Monday; `tzOffsetMin` =
// minutes EAST of UTC (analytics.ts `tzOffsetMin()`).
import { invoke } from "@tauri-apps/api/core";
import { shiftDay, tzOffsetMin, type Day } from "./analytics";
import type { Sport } from "./activities";
import { isCycling } from "./wear";
import type { Feedback, PlannedExercise, StrengthSession } from "./strength";
import type { Category, Workout } from "./library";
import type { WorkoutKind } from "./editor";
import type { TrainingSettings, Goal } from "./training";
import type { RideInfo } from "./ride";
import { categoryColor } from "./libraryView";
import { ZONES } from "./chart";

// ---- records ----

/** One weekday of the wizard's week grid. `minutes`: 15-min steps, 0–360. */
export interface DaySlot { ride: boolean; minutes: number }

export type PlanLength = { kind: "weeks"; weeks: number } | { kind: "event"; date: Day; name: string | null };
export type EventKind = "climb" | "timeTrial" | "crit" | "roadRace" | "longRide" | "gravel";
/** a = the plan is built for it, b = important, c = along the way. */
export type Priority = "a" | "b" | "c";
/** A race the plan trains for (D-61). */
export interface PlanEvent { date: Day; name: string | null; kind: EventKind; priority: Priority }
export type PlanStyle = "polarized" | "sweetSpot";

/** What the wizard asked. */
export interface PlanRequest {
  /** First day (any weekday; week 1 is the ISO week containing it). */
  start: Day;
  length: PlanLength;
  goal: Goal;
  style: PlanStyle;
  /** Ramp test in week 1 and in the last week. */
  ftpTests: boolean;
  /** Monday..Sunday (7 entries). */
  grid: DaySlot[];
  /** Integer below 2^53. */
  seed: number;
  /** "You ride now" (h/week): the plan starts from at least this many hours' worth of TSS. */
  currentHours?: number | null;
  /** Minimum rest days per week (1-3); null or absent = Auto from experience (D-53). */
  restDays?: number | null;
  /** The races (D-61); empty: `length` alone (an older event plan has its one race there). */
  events?: PlanEvent[];
}

export type Phase = "base" | "build" | "peak" | "recovery" | "taper";
export interface PlanWeek {
  /** 1-based. */
  index: number;
  /** Monday. */
  start: Day;
  phase: Phase;
  targetTss: number;
  /** Planned riding time (min). */
  targetMin: number;
  /** The week's load target as the plan set it (D-53); absent in older plans. */
  askedTss?: number;
}

/** `plan/{id}`; at most one live plan (D-48: deleted, never archived). */
export interface Plan {
  id: string;
  updatedAt: number;
  deleted: boolean;
  createdAt: number;
  name: string;
  request: PlanRequest;
  weeks: PlanWeek[];
  /** Week-grid history, oldest first (empty when never changed): each grid applies from `from` on.
   *  The first entry keeps the creation grid; `request.grid` is the latest. */
  gridChanges?: GridChange[];
  /** The plan as it stood when the current week began (D-35); absent in older plans. */
  anchor?: PlanAnchor;
}

/** Frozen for one week: recovery weeks move at most one week from these phases, and the
 *  real Form % is compared with the projected one (D-35, D-34). */
export interface PlanAnchor {
  /** Monday of the week it was frozen in. */
  weekStart: Day;
  /** Every week's phase, in order. */
  phases: Phase[];
  /** Projected Form % going into each day of that week, Monday first. */
  formPct: number[];
  /** More tired than projected on some day of that week; holds until the week ends. */
  tired?: boolean;
  /** Clearly fresher than projected on some day of that week (tired wins). */
  fresh?: boolean;
  /** That loading week rode 65 % of its asked load or less; holds until the week ends. */
  light?: boolean;
}

export interface GridChange { from: Day; grid: DaySlot[] }

export type Role = "key" | "long" | "easy" | "recovery" | "test" | "event" | "strength";
export type SessionKind =
  | { type: "workout"; workoutKind: WorkoutKind }
  | { type: "library"; workoutId: string }
  | { type: "ftpTest" }
  | { type: "event" }
  | { type: "groupRide"; feel: "easy" | "steady" | "hard" }
  | { type: "strength"; session: StrengthSession; exercises: PlannedExercise[] };

/** What Easier replaced (Undo restores it). */
export interface EasedFrom {
  kind: SessionKind;
  title: string;
  targetTss: number;
  intensity: number;
  workout: Workout | null;
  formatId: string | null;
  /** The original duration. */
  durationMin: number | null;
}

/** `session/{id}`: one planned session. */
export interface PlannedSession {
  id: string;
  updatedAt: number;
  deleted: boolean;
  /** null = scheduled by hand. */
  planId: string | null;
  date: Day;
  /** The generator's date ("moved from Tue" when it differs from `date`). */
  plannedDate: Day;
  role: Role;
  kind: SessionKind;
  title: string;
  durationMin: number;
  targetTss: number;
  /** Generator intensity 1–5. */
  intensity: number;
  /** Embedded workout (generated workouts and tests), in its neutral form (D-46); null for
   *  library and event sessions. Ridden in BikeTo, it plays its indoor form (`workoutIndoorPreview`). */
  workout: Workout | null;
  formatId: string | null;
  skipped: boolean;
  activityId: string | null;
  /** Rides this session must not match ("Not this ride"); absent when empty. */
  refused?: string[];
  easedFrom: EasedFrom | null;
  /** The rider moved or changed it: the plan leaves it as it is (D-34), until "Reset". */
  pinned: boolean;
  /** Why the plan eased it by itself. */
  autoNote: string | null;
  /** The race a key session trains for (D-61). */
  forEvent: string | null;
  /** The rider's word on a done strength session (D-63); absent without one. */
  feedback?: Feedback;
}

// ---- computed ----

export type SessionStatus = "done" | "skipped" | "missed" | "today" | "planned";
export interface SessionState {
  id: string;
  status: SessionStatus;
  activityId: string | null;
  doneTss: number | null;
  /** Easier would make it easier (false: done, an event, or already a recovery ride at the floor). */
  canEase: boolean;
}

/** `plan_goal_focus`: a goal's intensity focus (display only). `hard` = Z3..Z6 shares of the hard
 *  riding (sum 1); `easy` = share of riding time in Z1–Z2; `dominant` = zone index 2..5. */
export interface GoalFocus { goal: Goal; easy: number; hard: number[]; dominant: number }

export interface PlanDraft {
  name: string;
  weeks: PlanWeek[];
  /** Ids empty, no workouts in the preview. */
  sessions: PlannedSession[];
  warnings: string[];
}

export type SignalKind = "formLow" | "monotonyHigh" | "rpeHigh";
export interface Signal { kind: SignalKind; value: number; message: string }

// ---- rolling availability (D-37) ----

/** A day's slot in force in the calendar: the override, else the active plan's grid (null outside the plan). */
export interface CalendarDay { date: Day; slot: DaySlot | null; overridden: boolean }
export type SessionWithState = PlannedSession & { state: SessionState };
/** One day of "Plan my week". */
export interface WindowDay {
  date: Day;
  /** The slot in force (the override, else the plan's grid; rest without a plan). */
  slot: DaySlot;
  /** The plan's grid on that date (null without an active plan covering it). */
  usual: DaySlot | null;
  overridden: boolean;
  sessions: SessionWithState[];
}
/** `availability_window`: today .. today + 6. */
export interface AvailabilityWindow { today: Day; days: WindowDay[]; weeks: PlanWeek[]; hasPlan: boolean }
export interface DayAvailability { date: Day; slot: DaySlot }

// ---- command results ----

export interface PlanContext {
  profile: TrainingSettings | null;
  /** Last 28 days of cycling, per week; null without rides. */
  currentWeeklyHours: number | null;
  currentWeeklyTss: number | null;
  ctl: number;
  activePlan: Plan | null;
}

export interface ActivityBrief {
  id: string;
  startTime: number;
  day: Day;
  name: string;
  sport: Sport;
  /** TSS, else hrTSS; null without one. */
  load: number | null;
  movingS: number;
  sessionId: string | null;
}

export interface Calendar {
  /** Live sessions in the range, by date. */
  sessions: PlannedSession[];
  /** One per session, same order. */
  states: SessionState[];
  /** Activities started in the range, oldest first. */
  activities: ActivityBrief[];
  /** The active plan's weeks overlapping the range. */
  weeks: PlanWeek[];
  plan: Plan | null;
  /** One per day of the range: the slot in force (D-37). */
  days: CalendarDay[];
}

export type TodaySession = PlannedSession & { state: SessionState; signals: Signal[] };
export interface Today {
  date: Day;
  sessions: TodaySession[];
  week: PlanWeek | null;
  /** Next not-skipped ride after today (≤ 90 days), for a rest day. */
  next: PlannedSession | null;
  hasPlan: boolean;
  /** Today's rides and strength workouts no session matched, by start time: "Count this ride". */
  unmatchedRides: ActivityBrief[];
}

/** One remaining plan week before and after a week-grid change. */
export interface RegridWeek {
  index: number;
  start: Day;
  phase: Phase;
  beforeTss: number;
  beforeMin: number;
  afterTss: number;
  afterMin: number;
}
/** `activity_ftp_estimate`: for an activity ridden from an FTP-test session. */
export interface FtpEstimate { best60W: number; ftpW: number }

// ---- commands ----

export const planContext = (tz: number = tzOffsetMin()) => invoke<PlanContext>("plan_context", { tzOffsetMin: tz });
/** Fast preview (no workouts). Rejects with a message for an invalid request. */
export const planPreview = (request: PlanRequest, tz: number = tzOffsetMin()) =>
  invoke<PlanDraft>("plan_preview", { request, tzOffsetMin: tz });
/** Generate with workouts and store. An existing plan is deleted with all its sessions (D-48):
 *  ask the rider first. */
export const planCreate = (request: PlanRequest, tz: number = tzOffsetMin()) =>
  invoke<Plan>("plan_create", { request, tzOffsetMin: tz });
/** Delete the plan and all its sessions (activities stay, D-48). */
export const planDelete = (id: string) => invoke<null>("plan_delete", { id });
/** What a new week grid from `from` (today — tomorrow once today's ride is done — .. the plan's
 *  last day) would do: fast, writes nothing. */
export const planRegridPreview = (id: string, grid: DaySlot[], restDays: number | null, from: Day, tz: number = tzOffsetMin()) =>
  invoke<RegridWeek[]>("plan_regrid_preview", { id, grid, restDays, from, tzOffsetMin: tz });
/** Apply a new week grid from `from` on. */
export const planRegrid = (id: string, grid: DaySlot[], restDays: number | null, from: Day, tz: number = tzOffsetMin()) =>
  invoke<Plan>("plan_regrid", { id, grid, restDays, from, tzOffsetMin: tz });
/** Change the races of the active plan (D-61); it then runs to the last one. */
export const planSetEvents = (id: string, events: PlanEvent[], tz: number = tzOffsetMin()) =>
  invoke<Plan>("plan_set_events", { id, events, tzOffsetMin: tz });
/** Bring the plan up to date with the rides and the days available (D-34); true when something
 *  changed (reload). Never rejects: nothing changes during a ride or without a backend. */
export const planAdapt = (tz: number = tzOffsetMin()): Promise<boolean> =>
  invoke<boolean>("plan_adapt", { tzOffsetMin: tz }).catch(() => false);
/** `plan_rest_policy`: the rule behind Auto rest days for a loading week (D-53). */
export interface RestPolicy { minRest: number; maxStreak: number }
export const planRestPolicy = (request: PlanRequest) => invoke<RestPolicy>("plan_rest_policy", { request });
export const calendarRange = (from: Day, to: Day, tz: number = tzOffsetMin()) =>
  invoke<Calendar>("calendar_range", { from, to, tzOffsetMin: tz });
export const today = (tz: number = tzOffsetMin()) => invoke<Today>("today", { tzOffsetMin: tz });
/** "Plan my week": the next 7 days (today included) with the slot in force and their sessions. */
export const availabilityWindow = (tz: number = tzOffsetMin()) =>
  invoke<AvailabilityWindow>("availability_window", { tzOffsetMin: tz });
/** Store the rider's slots for some dates (a slot equal to the plan's grid deletes the
 *  override; dates outside today .. today + 6 are refused). The plan adapts. */
export const availabilitySet = (days: DayAvailability[], tz: number = tzOffsetMin()) =>
  invoke<AvailabilityWindow>("availability_set", { days, tzOffsetMin: tz });
/** "Reset week" (D-47): the sessions of the next 7 days the rider moved, changed or skipped go back
 *  to the plan. Resolves to how many. */
export const weekReset = (tz: number = tzOffsetMin()) => invoke<number>("week_reset", { tzOffsetMin: tz });
/** "Reset" on one session: the plan decides about it again (it may go away). */
export const sessionReset = (id: string, tz: number = tzOffsetMin()) => invoke<null>("session_reset", { id, tzOffsetMin: tz });
/** Move a session (today or later; the past is refused). The plan then leaves it there. */
export const sessionMove = (id: string, date: Day, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_move", { id, date, tzOffsetMin: tz });
export type GroupFeel = "easy" | "steady" | "hard";
/** Add a group ride (today or later, 30 to 600 min). */
export const addGroupRide = (title: string, date: Day, durationMin: number, feel: GroupFeel, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_add_group", { title, date, durationMin, feel, tzOffsetMin: tz });
export const sessionSkip = (id: string, skipped: boolean, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_skip", { id, skipped, tzOffsetMin: tz });
/** "Not this ride": the session stops matching that ride. */
export const sessionRefuseRide = (id: string, activityId: string, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_refuse_ride", { id, activityId, tzOffsetMin: tz });
/** "Count this ride": the session is done by that ride. */
export const sessionCountRide = (id: string, activityId: string, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_count_ride", { id, activityId, tzOffsetMin: tz });
export const sessionEase = (id: string, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_ease", { id, tzOffsetMin: tz });
export const sessionUndoEase = (id: string, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_undo_ease", { id, tzOffsetMin: tz });
/** Add a library workout to a day (today or later). */
export const sessionSchedule = (workoutId: string, date: Day, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_schedule", { workoutId, date, tzOffsetMin: tz });
/** Every goal's intensity focus for the wizard's goal cards. */
export const planGoalFocus = (style: PlanStyle) => invoke<GoalFocus[]>("plan_goal_focus", { style });
export const sessionDelete = (id: string, tz: number = tzOffsetMin()) => invoke<null>("session_delete", { id, tzOffsetMin: tz });
/** Load the session as the current ride, in its indoor form (D-46); the saved activity gets `sessionId`. */
export const rideLoadSession = (id: string) => invoke<RideInfo>("ride_load_session", { id });
/** Save dialog (Android: SAF) for a zip of the plan's `.zwo` files; null when cancelled. */
export const planExportZwo = (id: string) => invoke<string | null>("plan_export_zwo", { id });
export const activityFtpEstimate = (id: string) => invoke<FtpEstimate | null>("activity_ftp_estimate", { id });

// ---- helpers ----

export const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

/** 0 = Monday … 6 = Sunday. */
export function weekdayOf(day: Day): number {
  const [y, m, d] = day.split("-").map(Number);
  return (new Date(Date.UTC(y, m - 1, d)).getUTCDay() + 6) % 7;
}

/** Monday of `day`'s week. */
export const weekStartOf = (day: Day): Day => shiftDay(day, -weekdayOf(day));

/** The 7 days (Mon..Sun) of `day`'s week. */
export const weekDays = (day: Day): Day[] => Array.from({ length: 7 }, (_, i) => shiftDay(weekStartOf(day), i));

/** Weeks the month view shows: the one before the anchor's, the anchor's, and two after. */
export const VIEW_WEEKS = 4;

/** The month view's weeks around `day`, each from its Monday. */
export function viewWeeks(day: Day): Day[][] {
  const first = shiftDay(weekStartOf(day), -7);
  return Array.from({ length: VIEW_WEEKS }, (_, i) => weekDays(shiftDay(first, 7 * i)));
}

/** Number of days from `a` to `b` (b − a). */
export function daysBetween(a: Day, b: Day): number {
  const ms = (s: Day) => {
    const [y, m, d] = s.split("-").map(Number);
    return Date.UTC(y, m - 1, d);
  };
  return Math.round((ms(b) - ms(a)) / 86_400_000);
}

/** "Tue" when the session was moved from its planned day, else null. */
export const movedFrom = (s: Pick<PlannedSession, "date" | "plannedDate">): string | null =>
  s.date === s.plannedDate ? null : WEEKDAYS[weekdayOf(s.plannedDate)];

const WORKOUT_CATEGORY: Record<WorkoutKind, Category> = {
  recovery: "recovery",
  endurance: "endurance",
  tempo: "tempo",
  sweet_spot: "sweetSpot",
  threshold: "threshold",
  vo2max: "vo2max",
  anaerobic: "anaerobic",
  mixed: "mixed",
  openers: "endurance",
};

/** The library category a session reads as (its zone colour). A library session takes the
 *  workout's category when known; events read as VO2max. */
export function sessionCategory(kind: SessionKind, libraryCategory?: Category | null): Category {
  switch (kind.type) {
    case "workout": return WORKOUT_CATEGORY[kind.workoutKind] ?? "endurance";
    case "library": return libraryCategory ?? "endurance";
    case "ftpTest": return "ftpTest";
    case "event": return "vo2max";
    case "groupRide":
    case "strength": return "endurance";
  }
}

/** Zone colour of a session chip (one palette app-wide, D-31). */
export const sessionColor = (kind: SessionKind, libraryCategory?: Category | null): string =>
  kind.type === "groupRide" || kind.type === "strength" ? "var(--muted)" : kind.type === "event" ? ZONES[4].color : categoryColor(sessionCategory(kind, libraryCategory));

export const PHASE_LABELS: Record<Phase, string> = {
  base: "Base", build: "Build", peak: "Peak", recovery: "Recovery", taper: "Taper",
};
export const ROLE_LABELS: Record<Role, string> = {
  key: "Key session", long: "Long ride", easy: "Easy", recovery: "Recovery", test: "FTP test", event: "Event", strength: "Strength",
};

/** A ride day with some time. */
export const isRideSlot = (s: DaySlot) => s.ride && s.minutes > 0;

/** Same slot for the plan: both rest, or the same time (as src-tauri compares them). */
export const sameSlot = (a: DaySlot, b: DaySlot) =>
  (!isRideSlot(a) && !isRideSlot(b)) || (isRideSlot(a) && isRideSlot(b) && a.minutes === b.minutes);

/** The slot in force on `day` from a calendar (undefined when the range doesn't cover it). */
export const calendarDay = (cal: Pick<Calendar, "days">, day: Day): CalendarDay | undefined =>
  (cal.days ?? []).find((d) => d.date === day);

/** Rides and minutes the week grid offers (ride days with time). */
export function gridTotals(grid: DaySlot[]): { rides: number; minutes: number } {
  const days = grid.filter((d) => d.ride && d.minutes > 0);
  return { rides: days.length, minutes: days.reduce((s, d) => s + Math.min(d.minutes, 360), 0) };
}

/** Sessions of one day, by date, from a calendar (with their states). */
export function sessionsOn(cal: Pick<Calendar, "sessions" | "states">, day: Day): { session: PlannedSession; state: SessionState | undefined }[] {
  return cal.sessions
    .filter((s) => s.date === day)
    .map((session) => ({ session, state: cal.states.find((st) => st.id === session.id) }));
}

/** Activities of a day not matched to any session (grey chips). */
export function unmatchedActivities(cal: Pick<Calendar, "states" | "activities">, day: Day): ActivityBrief[] {
  const used = new Set(cal.states.map((s) => s.activityId).filter((x): x is string => !!x));
  return cal.activities.filter((a) => a.day === day && !used.has(a.id));
}

/** The unmatched rides and strength workouts of a day ("Count this ride"); `countable` picks a session's. */
export const unmatchedRides = (cal: Pick<Calendar, "states" | "activities">, day: Day): ActivityBrief[] =>
  unmatchedActivities(cal, day).filter((a) => isCycling(a.sport) || a.sport === "strength");

/** The rider has changed it: "Reset" hands it back to the plan. */
export const isTouched = (s: Pick<PlannedSession, "planId" | "pinned" | "skipped" | "date" | "plannedDate">): boolean =>
  s.planId !== null && (s.pinned || s.skipped || s.date !== s.plannedDate);

/** A race of the plan: its day is changed in the plan's races. */
export const isPlanRace = (s: Pick<PlannedSession, "planId" | "kind">): boolean => s.planId !== null && s.kind.type === "event";

/** The races of a plan, by date (Rust's `targets`: an older event plan has one in `length`). */
export function planEvents(r: Pick<PlanRequest, "length" | "events">): PlanEvent[] {
  const list: PlanEvent[] = r.events?.length ? r.events
    : r.length.kind === "event" ? [{ date: r.length.date, name: r.length.name, kind: "roadRace", priority: "a" }] : [];
  return list.map((e) => ({ ...e })).sort((a, b) => (a.date < b.date ? -1 : a.date > b.date ? 1 : 0));
}

/** Last day of a plan: the event day, else the last week's Sunday. */
export function planLastDay(p: Pick<Plan, "request" | "weeks">): Day {
  if (p.request.length.kind === "event") return p.request.length.date;
  const last = p.weeks[p.weeks.length - 1];
  return last ? shiftDay(last.start, 6) : p.request.start;
}

/** The week grid in force on `day` (`gridChanges`, else `request.grid`). */
export function gridOn(p: Pick<Plan, "request" | "gridChanges">, day: Day): DaySlot[] {
  const changes = p.gridChanges ?? [];
  for (let i = changes.length - 1; i >= 0; i--) if (changes[i].from <= day) return changes[i].grid;
  return p.request.grid;
}

/** Totals of a regrid preview's weeks. */
export function regridTotals(weeks: RegridWeek[]): { beforeTss: number; afterTss: number; beforeMin: number; afterMin: number } {
  return weeks.reduce(
    (t, w) => ({
      beforeTss: t.beforeTss + w.beforeTss,
      afterTss: t.afterTss + w.afterTss,
      beforeMin: t.beforeMin + w.beforeMin,
      afterMin: t.afterMin + w.afterMin,
    }),
    { beforeTss: 0, afterTss: 0, beforeMin: 0, afterMin: 0 },
  );
}
