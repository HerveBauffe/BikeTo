// Pure helpers of "Plan my week" (D-37) and of the
// Calendar's per-day availability. Tested in weekPlanner.test.ts.
import { isRideSlot, sameSlot, type DayAvailability, type DaySlot, type SessionWithState, type WindowDay } from "./plan";
import { hm } from "./planWizard";
import { isStrength } from "./strength";

/** "Off" (not available), "1 h 30"; "" for an unknown slot. */
export function slotText(s: DaySlot | null | undefined): string {
  if (!s) return "";
  if (!isRideSlot(s)) return "Off";
  return hm(s.minutes);
}

/**
 * What an empty day says (D-53): "Off" when the rider can't ride, "Rest" when they could but the
 * active plan has nothing on it (planned rest), else null (show the time / "Nothing planned").
 * `sessions` counts everything on the day (sessions and rides); `unsettled` marks an edit not
 * saved yet, where the plan hasn't had its say.
 */
export function emptyDayLabel(slot: DaySlot, inPlan: boolean, sessions: number, unsettled = false): "Off" | "Rest" | null {
  if (!isRideSlot(slot)) return "Off";
  return inPlan && sessions === 0 && !unsettled ? "Rest" : null;
}

/** The editable copy of the window's slots (one per day). */
export const draftOf = (days: WindowDay[]): DaySlot[] => days.map((d) => ({ ...d.slot }));

/** Days whose draft slot differs from the slot in force: what the next save stores. */
export function changedDays(days: WindowDay[], draft: DaySlot[]): DayAvailability[] {
  return days.flatMap((d, i) => (draft[i] && !sameSlot(d.slot, draft[i]) ? [{ date: d.date, slot: { ...draft[i] } }] : []));
}

/** The draft differs from the plan's usual slot (a "usual" reset is offered). */
export const isUnusual = (day: WindowDay, slot: DaySlot) => !!day.usual && !sameSlot(day.usual, slot);

/** A session that takes riding time on its day: not skipped, not missed, not strength (on top, D-63). */
const counts = (s: SessionWithState) => !isStrength(s) && !s.skipped && s.state.status !== "skipped" && s.state.status !== "missed";

/** A ride of the day is done (strength may come before it). */
export const riddenOn = (day: Pick<WindowDay, "sessions">) => day.sessions.some((s) => !isStrength(s) && s.state.status === "done");

/** Minutes planned on a day (done sessions included). */
export const plannedMinutes = (day: Pick<WindowDay, "sessions">) =>
  day.sessions.filter(counts).reduce((m, s) => m + s.durationMin, 0);

/**
 * How a day's planned sessions sit with `slot`: "ok", "over" (more minutes than the slot) or
 * "rest" (sessions on a rest day). Done sessions count: they took the time already.
 */
export function dayFit(day: Pick<WindowDay, "sessions">, slot: DaySlot): "ok" | "over" | "rest" {
  const min = plannedMinutes(day);
  if (min === 0) return "ok";
  if (!isRideSlot(slot)) return "rest";
  return min > slot.minutes ? "over" : "ok";
}

/** Totals of the window: ride days, available and planned minutes. */
export function windowTotals(days: WindowDay[], draft: DaySlot[]): { rides: number; available: number; planned: number } {
  const rides = draft.filter(isRideSlot);
  return {
    rides: rides.length,
    available: rides.reduce((m, s) => m + s.minutes, 0),
    planned: days.reduce((m, d) => m + plannedMinutes(d), 0),
  };
}

/** The line after "Reset week" (D-47), from the number of sessions handed back to the plan. */
export const resetNote = (n: number): string =>
  n ? `${n} ${n === 1 ? "session" : "sessions"} back to the plan.` : "Nothing to reset: this week is all the plan's.";
