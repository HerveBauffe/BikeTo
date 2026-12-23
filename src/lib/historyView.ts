// History list logic (pure, tested in historyView.test.ts): the filters, and the activities
// grouped by week or month (D-40).
import type { Activity } from "./activities";
import { activityLoad, dayOf, shiftDay, tzOffsetMin, type Day } from "./analytics";
import { weekStartOf } from "./plan";
import { isCycling } from "./wear";

export type HistoryBy = "week" | "month";
export type HistoryType = "all" | "indoor" | "outdoor" | "other";
export interface HistoryFilter {
  type: HistoryType;
  /** "all", "none" (cycling rides without a bike) or a bike id. */
  bike: string;
  /** "all" or "2026". */
  year: string;
}
export const NO_FILTER: HistoryFilter = { type: "all", bike: "all", year: "all" };

/** The local day an activity started on (its own UTC offset then, so summer time is right). */
export const activityDay = (a: Pick<Activity, "startTime">): Day => dayOf(a.startTime, tzOffsetMin(new Date(a.startTime)));

const typeOf = (a: Activity): HistoryType => (!isCycling(a.sport) ? "other" : a.sport === "indoorCycling" ? "indoor" : "outdoor");

export function filterHistory(list: Activity[], f: HistoryFilter): Activity[] {
  return list.filter((a) =>
    (f.type === "all" || typeOf(a) === f.type) &&
    (f.year === "all" || activityDay(a).startsWith(f.year)) &&
    (f.bike === "all" || (isCycling(a.sport) && (f.bike === "none" ? !a.bikeId : a.bikeId === f.bike))));
}

/** The years with activities, latest first. */
export const historyYears = (list: Activity[]): string[] =>
  [...new Set(list.map((a) => activityDay(a).slice(0, 4)))].sort().reverse();

export interface HistoryGroup { key: string; label: string; items: Activity[]; movingS: number; load: number }

/** The list (newest first) in groups of one week (Monday's date as key) or month ("2026-12"). */
export function groupHistory(list: Activity[], by: HistoryBy, today: Day): HistoryGroup[] {
  const groups = new Map<string, HistoryGroup>();
  for (const a of list) {
    const day = activityDay(a);
    const key = by === "month" ? day.slice(0, 7) : weekStartOf(day);
    let g = groups.get(key);
    if (!g) groups.set(key, (g = { key, label: by === "month" ? monthLabel(key) : weekLabel(key, today), items: [], movingS: 0, load: 0 }));
    g.items.push(a);
    g.movingS += a.movingS;
    g.load += activityLoad(a)?.value ?? 0;
  }
  return [...groups.values()].sort((a, b) => (a.key < b.key ? 1 : -1));
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const short = (m: number) => MONTHS[m - 1].slice(0, 3);

function monthLabel(key: string): string {
  const [y, m] = key.split("-").map(Number);
  return `${MONTHS[m - 1]} ${y}`;
}

/** "This week", "Last week", "30 Nov – 6 Dec 2026". */
function weekLabel(monday: Day, today: Day): string {
  const now = weekStartOf(today);
  if (monday === now) return "This week";
  if (monday === shiftDay(now, -7)) return "Last week";
  const [y0, m0, d0] = monday.split("-").map(Number);
  const [y1, m1, d1] = shiftDay(monday, 6).split("-").map(Number);
  const from = y0 !== y1 ? `${d0} ${short(m0)} ${y0}` : m0 !== m1 ? `${d0} ${short(m0)}` : `${d0}`;
  return `${from} – ${d1} ${short(m1)} ${y1}`;
}
