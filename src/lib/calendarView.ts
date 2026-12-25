// Calendar display logic (pure, tested in calendarView.test.ts): the visible days and
// paging, the chips of a day, the week header totals, the drag gesture (press decision and drop target).
import { shiftDay, type Day } from "./analytics";
import type { Category } from "./library";
import { categoryLabel } from "./libraryView";
import { kindLabel } from "./editor";
import { FREE_RIDE_COLOR } from "./chart";
import { isStrength } from "./strength";
import {
  daysBetween, isPlanRace, movedFrom, sessionColor, sessionsOn, unmatchedActivities, weekDays, weekStartOf,
  type Calendar, type PlanWeek, type PlannedSession, type SessionKind, type SessionState, type SessionStatus,
} from "./plan";

const SHORT = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const parts = (d: Day) => d.split("-").map(Number) as [number, number, number];

/** "14 Dec – 10 Jan"; with the year when it is another one and today is not shown. */
export function rangeTitle(from: Day, to: Day, today: Day): string {
  const [y0, m0, d0] = parts(from);
  const [y1, m1, d1] = parts(to);
  const now = parts(today)[0];
  const near = from <= today && today <= to;
  const year = near || (y0 === now && y1 === now) ? "" : ` ${y1}`;
  return `${d0}${m0 === m1 ? "" : ` ${SHORT[m0 - 1]}`} – ${d1} ${SHORT[m1 - 1]}${year}`;
}

/** Day of the month ("7"). */
export const dayNumber = (d: Day) => String(parts(d)[2]);

// ---- chips ----

export const STATUS_ICON: Record<SessionStatus, string | null> = {
  done: "✓", skipped: "✕", missed: "!", today: null, planned: null,
};
export const STATUS_LABEL: Record<SessionStatus, string> = {
  done: "Done", skipped: "Skipped", missed: "Missed", today: "Today", planned: "Planned",
};

export const ACTIVITY_COLOR = FREE_RIDE_COLOR;

export type DayChip =
  | {
      type: "session";
      id: string;
      title: string;
      durationMin: number;
      /** Time ridden, once done; null before. */
      doneMin: number | null;
      /** null for strength until it is done. */
      tss: number | null;
      /** A done ride's target, to compare with; null for the others. */
      plannedTss: number | null;
      color: string;
      status: SessionStatus;
      icon: string | null;
      eased: boolean;
      /** "Tue" when moved from its planned day. */
      movedFrom: string | null;
      /** A done session can't be dragged or moved, nor a race of the plan. */
      movable: boolean;
      session: PlannedSession;
      state: SessionState | undefined;
    }
  | { type: "activity"; id: string; title: string; durationMin: number; tss: number | null; color: string };

/** The chips of one day: its rides (calendar order), then its strength, then the done activities matched to none. */
export function dayChips(
  cal: Pick<Calendar, "sessions" | "states" | "activities">, day: Day, categoryOf: (workoutId: string) => Category | null = () => null,
): DayChip[] {
  const sessions: DayChip[] = sessionsOn(cal, day).sort((a, b) => Number(isStrength(a.session)) - Number(isStrength(b.session))).map(({ session: s, state }) => {
    const status = state?.status ?? "planned";
    const cat = s.kind.type === "library" ? categoryOf(s.kind.workoutId) : null;
    const ride = status === "done" ? cal.activities.find((a) => a.id === state?.activityId) : undefined;
    return {
      type: "session",
      id: s.id,
      title: s.title,
      durationMin: s.durationMin,
      doneMin: ride ? Math.round(ride.movingS / 60) : null,
      tss: isStrength(s) && state?.doneTss == null ? null : Math.round(state?.doneTss ?? s.targetTss),
      plannedTss: status === "done" && state?.doneTss != null && !isStrength(s) && s.targetTss > 0 ? Math.round(s.targetTss) : null,
      color: sessionColor(s.kind, cat),
      status,
      icon: STATUS_ICON[status],
      eased: !!s.easedFrom,
      movedFrom: movedFrom(s),
      movable: status !== "done" && !isPlanRace(s),
      session: s,
      state,
    };
  });
  const acts: DayChip[] = unmatchedActivities(cal, day).map((a) => ({
    type: "activity",
    id: a.id,
    title: a.name || "Activity",
    durationMin: Math.round(a.movingS / 60),
    tss: a.load == null ? null : Math.round(a.load),
    color: ACTIVITY_COLOR,
  }));
  return [...sessions, ...acts];
}

export interface LoadBar {
  /** Shares of the bar (%): the planned load ridden, then what went over it. */
  done: number;
  extra: number;
  /** "+16", "−9", "±0"; "+1h10" for times. */
  diff: string;
  /** More than 10 % over. */
  tooMuch: boolean;
}

/** Ridden against planned: the bar is full when the plan is met and part-filled under it. Over it, the
 *  whole bar is the load ridden: the planned part shrinks and the extra fills the rest. The same goes
 *  for time, in minutes, with `text` = `compactHours`. */
export function loadBar(done: number, planned: number, text: (v: number) => string = String): LoadBar {
  const d = Math.round(done) - Math.round(planned);
  const top = Math.max(done, planned, 1);
  return {
    done: (Math.min(done, planned) / top) * 100,
    extra: (Math.max(0, done - planned) / top) * 100,
    diff: d === 0 ? "±0" : d > 0 ? `+${text(d)}` : `−${text(-d)}`,
    tooMuch: done > planned * 1.1,
  };
}

/** "1 h 30", "45 min". */
export function durationText(min: number): string {
  const m = Math.max(0, Math.round(min));
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h${m % 60 ? ` ${String(m % 60).padStart(2, "0")}` : ""}`;
}

/** What a session is, for the sheet ("Sweet spot", "FTP test"…). */
export function kindText(kind: SessionKind, libraryCategory?: Category | null): string {
  switch (kind.type) {
    case "workout": return kindLabel(kind.workoutKind);
    case "library": return libraryCategory ? categoryLabel(libraryCategory) : "Library workout";
    case "ftpTest": return "FTP test";
    case "event": return "Event";
    case "groupRide": return "Group ride";
    case "strength": return "Strength";
  }
}

/** Events are a time and load target: no workout unless eased. */
export const isTargetOnly = (s: Pick<PlannedSession, "kind">) => s.kind.type === "event" || s.kind.type === "groupRide";
/** Ride is offered when there is something to play; strength is done on the watch. */
export const canRide = (s: Pick<PlannedSession, "kind" | "easedFrom">) => !isStrength(s) && (!isTargetOnly(s) || !!s.easedFrom);

// ---- header totals ----

export interface WeekTotals {
  /** The active plan's week (null outside the plan). */
  week: PlanWeek | null;
  /** The current week: `planned` is then what the week will come to. */
  current: boolean;
  plannedTss: number;
  plannedMin: number;
  doneTss: number;
  doneMin: number;
}

/** Done (every activity of those days: load and moving time) and planned for the 7 days of `days`.
 *  Planned is, in the current week, the projection: done + the sessions still to ride from `today`
 *  on (not done, nor missed today); in the others the plan week's targets, else the sum of the week's not-skipped sessions.
 *  Strength comes on top (D-63): never in the planned values. */
export function weekTotals(cal: Pick<Calendar, "sessions" | "states" | "activities" | "weeks">, days: Day[], today: Day): WeekTotals {
  const set = new Set(days);
  const current = set.has(today);
  const week = cal.weeks.find((w) => w.start === weekStartOf(days[0])) ?? null;
  const acts = cal.activities.filter((a) => set.has(a.day));
  const doneTss = acts.reduce((t, a) => t + (a.load ?? 0), 0);
  const doneMin = acts.reduce((t, a) => t + a.movingS / 60, 0);
  // done, or missed today (the day ridden without it: the plan makes it up on another day)
  const done = new Set(cal.states.filter((s) => s.status === "done" || s.status === "missed").map((s) => s.id));
  const own = cal.sessions.filter((s) => set.has(s.date) && !s.skipped && !isStrength(s) && (!current || (s.date >= today && !done.has(s.id))));
  const target = current ? null : week;
  return {
    week,
    current,
    plannedTss: target ? target.targetTss : (current ? doneTss : 0) + own.reduce((t, s) => t + s.targetTss, 0),
    plannedMin: target ? target.targetMin : (current ? doneMin : 0) + own.reduce((t, s) => t + s.durationMin, 0),
    doneTss,
    doneMin,
  };
}

export interface ViewTotals { plannedTss: number; plannedMin: number; doneTss: number; doneMin: number }

/** Totals of the days shown: planned = live, not-skipped rides (targetTss, durationMin); done = activities (load, movingS / 60). */
export function viewTotals(cal: Pick<Calendar, "sessions" | "activities">, days: Day[]): ViewTotals {
  const set = new Set(days);
  const own = cal.sessions.filter((s) => set.has(s.date) && !s.skipped && !isStrength(s));
  const acts = cal.activities.filter((a) => set.has(a.day));
  return {
    plannedTss: own.reduce((t, s) => t + s.targetTss, 0),
    plannedMin: own.reduce((t, s) => t + s.durationMin, 0),
    doneTss: acts.reduce((t, a) => t + (a.load ?? 0), 0),
    doneMin: acts.reduce((t, a) => t + a.movingS / 60, 0),
  };
}

/** Compact duration for tight cells: "45m", "4h", "1h30". */
export function compactHours(min: number): string {
  const m = Math.round(min);
  if (m < 60) return `${m}m`;
  return m % 60 ? `${Math.floor(m / 60)}h${String(m % 60).padStart(2, "0")}` : `${m / 60}h`;
}

/** Days a session can be moved or added to: today and later. */
export const canTarget = (day: Day, today: Day) => day >= today;

// ---- drag ----

/** Touch hold before a chip lifts; mouse/touch travel limits (px). */
export const LONG_PRESS_MS = 420;
export const MOUSE_SLOP = 6;
export const TOUCH_SLOP = 10;

/**
 * What a press on a chip becomes: a mouse drag starts after `MOUSE_SLOP` px; a touch (or pen)
 * press lifts after `LONG_PRESS_MS` without moving, and moving first means a scroll ("cancel").
 */
export function pressDecision(p: { pointerType: string; dx: number; dy: number; heldMs: number }): "drag" | "cancel" | "wait" {
  const dist = Math.hypot(p.dx, p.dy);
  if (p.pointerType === "mouse") return dist >= MOUSE_SLOP ? "drag" : "wait";
  if (dist > TOUCH_SLOP) return p.heldMs >= LONG_PRESS_MS ? "drag" : "cancel";
  return p.heldMs >= LONG_PRESS_MS ? "drag" : "wait";
}

export interface CellRect { day: Day; left: number; top: number; right: number; bottom: number }

/** The day cell under the point; between cells (gaps), the nearest one within 24 px; else null. */
export function dropTarget(x: number, y: number, cells: CellRect[]): Day | null {
  let best: Day | null = null;
  let bestD = 24;
  for (const c of cells) {
    const dx = Math.max(0, c.left - x, x - c.right);
    const dy = Math.max(0, c.top - y, y - c.bottom);
    if (dx === 0 && dy === 0) return c.day;
    const d = Math.hypot(dx, dy);
    if (d < bestD) {
      bestD = d;
      best = c.day;
    }
  }
  return best;
}

/** Label of a week row of the week view, from its Monday against the current week (never the anchor). */
export const weekRowLabel = (monday: Day, today: Day): string => {
  const d = daysBetween(weekStartOf(today), monday);
  return d === -7 ? "Last week" : d === 0 ? "This week" : d === 7 ? "Next week" : `Week of ${dayNumber(monday)} ${SHORT[parts(monday)[1] - 1]}`;
};
