// The week screen's changes: typed wrappers (src-tauri/src/week.rs, velo-core plan/moves.rs) and
// pure helpers, tested in week.test.ts.
import { invoke } from "@tauri-apps/api/core";
import { tzOffsetMin, type Day } from "./analytics";
import { durationText } from "./calendarView";
import { WEEKDAYS, weekdayOf, type AvailabilityWindow, type DayAvailability, type PlannedSession } from "./plan";
import { isStrength } from "./strength";

export type WeekChange =
  | { type: "slots"; days: DayAvailability[] }
  | { type: "shorten"; id: string; minutes: number }
  /** The day it leaves becomes a day off. */
  | { type: "move"; id: string; date: Day }
  | { type: "skip"; id: string }
  | { type: "ease"; id: string };

export interface ChangedDay { date: Day; /** The rides it had before. */ was: PlannedSession[] }
/** The next 7 days after a change, against before. */
export interface WeekPreview { window: AvailabilityWindow; changed: ChangedDay[]; tssBefore: number; tssAfter: number }
export interface DayOption { date: Day; /** Rides planned that day; empty: free. */ planned: string[]; note: string | null; best: boolean }

/** What a change would do; nothing is stored. */
export const weekPreview = (change: WeekChange) => invoke<WeekPreview>("week_preview", { change, tzOffsetMin: tzOffsetMin() });
export const weekApply = (change: WeekChange) => invoke<WeekPreview>("week_apply", { change, tzOffsetMin: tzOffsetMin() });
/** Takes the last change back; rejects when the plan changed since. */
export const weekUndo = () => invoke<null>("week_undo");
/** The days a session can move to. */
export const sessionDays = (id: string) => invoke<DayOption[]>("session_days", { id, tzOffsetMin: tzOffsetMin() });

const FULL = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
export const weekdayName = (d: Day) => FULL[weekdayOf(d)];
const short = (d: Day) => WEEKDAYS[weekdayOf(d)];

/** Up to four times shorter than `min`: quarter hours, half hours for a long ride. */
export function shortTimes(min: number): number[] {
  const step = min > 120 ? 30 : 15;
  const out: number[] = [];
  for (let m = 30; m < min; m += step) out.push(m);
  return out.length ? out.slice(-4) : min > 20 ? [20] : [];
}

/** Generated rides only: the others have a length of their own (Rust's `can_shorten`). */
export const canShorten = (s: Pick<PlannedSession, "kind" | "durationMin">) => s.kind.type === "workout" && s.durationMin > 20;

/** "was 2 h 30", "was Endurance", "was rest": what a day had, next to what it has now. */
export function wasText(was: PlannedSession[], now: PlannedSession[]): string {
  const rides = now.filter((s) => !isStrength(s) && !s.skipped);
  if (!was.length) return "was rest";
  if (was.length === 1 && rides.length === 1 && was[0].title === rides[0].title) {
    const [a, b] = [was[0], rides[0]];
    return a.durationMin !== b.durationMin ? `was ${durationText(a.durationMin)}` : `was ${Math.round(a.targetTss)} TSS`;
  }
  return `was ${was.map((s) => s.title).join(" and ")}`;
}

/** "Moved to Thursday. Fri and Sat adapted too." */
export function changeText(change: WeekChange, changed: Pick<ChangedDay, "date">[], from?: Day): string {
  const own = new Set<Day>(change.type === "move" ? [change.date] : []);
  if (from) own.add(from);
  const others = change.type === "slots" ? [] : changed.map((c) => c.date).filter((d) => !own.has(d)).map(short);
  const list = others.length > 1 ? `${others.slice(0, -1).join(", ")} and ${others.at(-1)}` : others[0];
  const first = {
    slots: () => (changed.length ? "Your plan fits the new times." : "Times saved. The plan stays the same."),
    shorten: () => `Shortened to ${durationText((change as { minutes: number }).minutes)}.`,
    move: () => `Moved to ${weekdayName((change as { date: Day }).date)}.`,
    skip: () => "Skipped.",
    ease: () => "Made easier.",
  }[change.type]();
  return list ? `${first} ${list} adapted too.` : first;
}
