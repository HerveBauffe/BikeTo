// The Stats view's pure helpers (D-58): metrics and units, ticks, SVG paths, year colours.
import type { Totals } from "./analytics";
import { kmIn, niceTicks as ticksBetween } from "./dashboardView";
import { distanceUnit, type Units } from "./settings";

export type StatMetric = "time" | "distance" | "ascent";

export const METRICS: { value: StatMetric; label: string }[] = [
  { value: "time", label: "Time" },
  { value: "distance", label: "Distance" },
  { value: "ascent", label: "Elevation" },
];

export const FT_PER_M = 3.28084;

/** Hours, km or mi, m or ft. */
export function metricValue(t: Totals, m: StatMetric, units: Units): number {
  if (m === "time") return t.movingS / 3600;
  if (m === "distance") return kmIn(t.distanceM / 1000, units);
  return units === "mi" ? t.ascentM * FT_PER_M : t.ascentM;
}

/** Rounded, with a no-break space between thousands. */
export const grouped = (v: number) => String(Math.round(v)).replace(/\B(?=(\d{3})+$)/g, " ");

/** "12h30", "227 km", "1 240 m". */
export function formatMetric(v: number, m: StatMetric, units: Units): string {
  if (m === "time") {
    const min = Math.round(v * 60);
    const h = grouped(Math.floor(min / 60));
    return min % 60 ? `${h}h${String(min % 60).padStart(2, "0")}` : `${h}h`;
  }
  const unit = m === "distance" ? distanceUnit(units) : units === "mi" ? "ft" : "m";
  // under 10 km the decimal matters (a short run, a tick at 2.5)
  const tenth = Math.round(v * 10) / 10;
  return `${m === "distance" && tenth < 10 ? tenth : grouped(v)} ${unit}`;
}

/** Round ticks from 0 to at least `max` (at least two, so a scale is never flat). */
export function niceTicks(max: number, count = 4): number[] {
  return max > 0 ? ticksBetween(0, max, count) : [0, 1];
}

export const seriesMax = (values: number[]) => Math.max(0, ...values);

// ---- paths ----

const r2 = (v: number) => Math.round(v * 100) / 100;

/** A cumulative line: it steps up at each point and runs on flat to `until`. */
export function stepPath(pts: [number, number][], until: number, x: (v: number) => number, y: (v: number) => number): string {
  if (!pts.length) return "";
  let d = `M${r2(x(pts[0][0]))},${r2(y(pts[0][1]))}`;
  for (const [px, py] of pts.slice(1)) d += `H${r2(x(px))}V${r2(y(py))}`;
  return `${d}H${r2(x(Math.max(until, pts[pts.length - 1][0])))}`;
}

/** A cumulative curve's totals on a day of the year. */
export function valueOn(points: [number, Totals][], day: number): Totals | null {
  let at: Totals | null = null;
  for (const [n, t] of points) {
    if (n > day) break;
    at = t;
  }
  return at;
}

// ---- years ----

/** Newest first (app.css). Older years share the muted tone. */
const YEAR_COLORS = ["var(--primary)", ...[2, 3, 4, 5, 6].map((n) => `var(--year-${n})`)];

/** Each year's colour, fixed by its rank among all years so that hiding one never repaints another. */
export function yearColors(years: number[]): Record<number, string> {
  const sorted = [...years].sort((a, b) => b - a);
  return Object.fromEntries(sorted.map((y, i) => [y, YEAR_COLORS[i] ?? "var(--muted)"]));
}

export interface Change { dir: "up" | "down" | "same"; label: string }

/** Change against the year before, in %; null with nothing to compare to. */
export function change(now: number, before: number | null | undefined): Change | null {
  if (!before) return null;
  const pct = Math.round(((now - before) / before) * 100);
  return { dir: pct > 0 ? "up" : pct < 0 ? "down" : "same", label: `${Math.abs(pct)} %` };
}

// ---- weekly window ----

/** The last visible index of a window of `length` over `total` items. */
export function clampEnd(end: number, total: number, length: number): number {
  return Math.max(Math.min(length, total) - 1, Math.min(total - 1, end));
}
