// The sentence under the aerobic progress figure.
import type { Aerobic, Day } from "./analytics";
import { shortDate } from "./dashboardView";

/** A difference under this is noise. */
const SAME_W = 4;

/** Days between two dates. */
const days = (a: Day, b: Day) => Math.round((Date.parse(b) - Date.parse(a)) / 86_400_000);

export function aerobicSays(a: Aerobic, today: Day): string {
  if (!a.before) return "The comparison comes with more steady rides.";
  const [date, w] = a.before;
  const since = days(date, today) > 350 ? "a year ago" : `on ${shortDate(date)}`;
  const d = Math.round(a.nowW) - Math.round(w);
  if (Math.abs(d) < SAME_W) return `About the same as ${since}.`;
  return `${Math.abs(d)} W ${d > 0 ? "more" : "less"} than ${since}, for the same heart rate.`;
}
