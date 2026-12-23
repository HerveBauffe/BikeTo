// What the Today screen shows (pure, tested): the week's seven marks, the session put forward,
// and the short lines under the titles.
import { type Day, type FormBand } from "./analytics";
import { durationText } from "./calendarView";
import { WEEKDAYS, sessionsOn, unmatchedActivities, weekDays, type Calendar, type PlannedSession, type TodaySession } from "./plan";
import { mainSetLine } from "./segmentInfo";
import { isStrength } from "./strength";
import { isCycling } from "./wear";

/** ridden: a ride was done. missed: a past day whose ride wasn't. */
export type DayMark = "ridden" | "missed" | "planned" | "rest";
export interface WeekDay { day: Day; letter: string; name: string; mark: DayMark; today: boolean }

type CalData = Pick<Calendar, "sessions" | "states" | "activities">;

/** Monday to Sunday of the week of `of` (`today`'s). Only rides count: strength is extra (D-63). */
export function weekMarks(cal: CalData, today: Day, of: Day = today): WeekDay[] {
  return weekDays(of).map((day, i) => {
    const rides = sessionsOn(cal, day).filter(({ session }) => !isStrength(session));
    const ridden = rides.some(({ state }) => state?.status === "done") || unmatchedActivities(cal, day).some((a) => isCycling(a.sport));
    const due = rides.some(({ session }) => !session.skipped);
    const mark: DayMark = ridden ? "ridden" : !due ? "rest" : day < today ? "missed" : "planned";
    return { day, letter: WEEKDAYS[i][0], name: WEEKDAYS[i], mark, today: day === today };
  });
}

/** The load of each of the week's activities, oldest first: together they make the week's TSS. */
export const weekLoads = (cal: Pick<Calendar, "activities">, today: Day): number[] => {
  const days = weekDays(today);
  return cal.activities
    .filter((a) => days.includes(a.day) && (a.load ?? 0) > 0)
    .sort((a, b) => (a.day < b.day ? -1 : a.day > b.day ? 1 : 0))
    .map((a) => a.load ?? 0);
};

/** Today's rides with the one to put forward first: the next to ride, else one done, else the first. */
export function mainRide(rides: TodaySession[]): { main: TodaySession | null; others: TodaySession[] } {
  const main =
    rides.find((s) => s.state.status !== "done" && !s.skipped) ?? rides.find((s) => s.state.status === "done") ?? rides[0] ?? null;
  return { main, others: rides.filter((s) => s !== main) };
}

/** "1 h 30, 92 TSS". */
export const effortText = (s: Pick<PlannedSession, "durationMin" | "targetTss">) => `${durationText(s.durationMin)}, ${Math.round(s.targetTss)} TSS`;

/** "4 × 8 min at 245 W"; the text as is without a power, null without a main set. */
export function mainSetText(p: { mainSet: string; mainSetPower: [number, number] | null } | null, ftpW: number): string | null {
  if (!p?.mainSet) return null;
  if (!p.mainSetPower) return p.mainSet;
  const watts = mainSetLine("x", p.mainSetPower, ftpW).replace("x, ", "");
  return `${p.mainSet.split(" @ ")[0]} at ${watts}`;
}

export const FORM_TEXT: Record<FormBand, string> = {
  transition: "Very fresh: fitness is fading",
  fresh: "Ready to race or test",
  neutral: "Neither fresh nor tired",
  optimal: "Tired enough to improve",
  overreaching: "Very tired: rest soon",
};
