// Dashboard and analytics display logic (pure, tested): scales and ticks for the hand-made SVG
// charts, band labels and colours, goal formatting, series helpers.
// The numbers themselves come from Rust (velo-core analytics, D-33).
import type {
  Best, Day, Fitness, FormBand, GoalProgress, PolarModel,
} from "./analytics";
import type { Sport } from "./activities";
import { ZONES } from "./chart";
import { KM_PER_MI, type Units } from "./settings";

// ---- scales and ticks ----

/** Linear map from [d0, d1] to [r0, r1]; a flat domain maps to the middle of the range. */
export function linear(d0: number, d1: number, r0: number, r1: number): (v: number) => number {
  if (d1 === d0) return () => (r0 + r1) / 2;
  const k = (r1 - r0) / (d1 - d0);
  return (v) => r0 + (v - d0) * k;
}

/** Log10 map from [d0, d1] (both > 0) to [r0, r1]. */
export function logScale(d0: number, d1: number, r0: number, r1: number): (v: number) => number {
  const l0 = Math.log10(Math.max(d0, 1e-9));
  const l1 = Math.log10(Math.max(d1, 1e-9));
  const f = linear(l0, l1, r0, r1);
  return (v) => f(Math.log10(Math.max(v, 1e-9)));
}

/** A "nice" step (1, 2, 2.5, 5 × 10ⁿ) close to `raw`. */
export function niceStep(raw: number): number {
  if (!(raw > 0) || !Number.isFinite(raw)) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(raw)));
  const f = raw / p;
  const m = f <= 1 ? 1 : f <= 2 ? 2 : f <= 2.5 ? 2.5 : f <= 5 ? 5 : 10;
  return m * p;
}

/** Round tick values covering [min, max] with about `count` intervals. Always includes 0 when in range. */
export function niceTicks(min: number, max: number, count = 4): number[] {
  if (!Number.isFinite(min) || !Number.isFinite(max)) return [0];
  if (max < min) [min, max] = [max, min];
  if (max === min) {
    if (max === 0) return [0];
    min = Math.min(0, min);
    max = Math.max(0, max);
  }
  const step = niceStep((max - min) / Math.max(1, count));
  const lo = Math.floor(min / step + 1e-9) * step;
  const hi = Math.ceil(max / step - 1e-9) * step;
  const out: number[] = [];
  for (let v = lo; v <= hi + step * 1e-6; v += step) out.push(Math.round(v / step) * step || 0);
  return out;
}

/** Nearest index of a pointer x among `n` evenly spaced points spanning [x0, x1]. */
export function nearestIndex(n: number, x: number, x0: number, x1: number): number {
  if (n <= 1 || x1 <= x0) return 0;
  const i = Math.round(((x - x0) / (x1 - x0)) * (n - 1));
  return Math.min(n - 1, Math.max(0, i));
}

/** Index of the value in sorted `xs` closest to `x`. */
export function nearestOf(xs: number[], x: number): number {
  let best = 0;
  xs.forEach((v, i) => {
    if (Math.abs(v - x) < Math.abs(xs[best] - x)) best = i;
  });
  return best;
}

/** SVG path through the points; null values break the line. */
export function linePath(values: (number | null)[], x: (i: number) => number, y: (v: number) => number): string {
  let d = "";
  let pen = false;
  values.forEach((v, i) => {
    if (v == null || !Number.isFinite(v)) {
      pen = false;
      return;
    }
    d += `${pen ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    pen = true;
  });
  return d;
}

/** Means of the buckets `from` to `to` (excluded), each of `size` samples from the start of the series: a
 *  window sliding over them never changes them. Null when a bucket has no value. */
export function bucketMeans(series: (number | null)[], size: number, from: number, to: number): (number | null)[] {
  return Array.from({ length: Math.max(0, to - from) }, (_, k) => {
    const v = series.slice((from + k) * size, (from + k + 1) * size).filter((x): x is number => x != null && Number.isFinite(x));
    return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null;
  });
}

/** Mean over `window` samples centred on each one; missing values are left out, and stay missing. */
export function rolling(series: (number | null)[], window: number): (number | null)[] {
  if (window <= 1) return series.slice();
  const ok = (v: number | null | undefined): v is number => v != null && Number.isFinite(v);
  const before = Math.floor((window - 1) / 2);
  const after = window - 1 - before;
  let sum = 0;
  let n = 0;
  const add = (v: number | null | undefined, by: 1 | -1) => {
    if (ok(v)) {
      sum += by * v;
      n += by;
    }
  };
  for (let i = 0; i < after; i++) add(series[i], 1);
  return series.map((v, i) => {
    add(series[i + after], 1);
    add(series[i - before - 1], -1);
    return ok(v) && n ? sum / n : null;
  });
}

/**
 * Seconds a ride's power line is averaged over: enough to read it, without hiding its intervals.
 * Outdoors, where power never settles, at least about 5 px of a chart `widthPx` wide.
 */
export function smoothingS(rideS: number, widthPx: number, outdoor: boolean): number {
  const base = rideS < 1200 ? 5 : rideS < 3600 ? 15 : 30;
  return outdoor && widthPx > 0 ? Math.max(base, Math.round((rideS / widthPx) * 5 / 30) * 30) : base;
}

export const hasValues = (s: (number | null)[] | null | undefined) => !!s && s.some((v) => v != null && Number.isFinite(v));

// ---- dates ----

export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const parts = (d: Day) => d.split("-").map(Number) as [number, number, number];
const weekday = (d: Day) => {
  const [y, m, dd] = parts(d);
  return new Date(Date.UTC(y, m - 1, dd)).getUTCDay();
};

/** "17 Nov". */
export function shortDate(d: Day): string {
  const [, m, dd] = parts(d);
  return `${dd} ${MONTHS[m - 1]}`;
}

/** "Tue 17 Nov", with the year when it is not `today`'s: "Wed 17 Nov 2021". */
export const datedLabel = (d: Day, today: Day) => longDate(d) + (parts(d)[0] === parts(today)[0] ? "" : ` ${parts(d)[0]}`);

/** "Tue 17 Nov". */
export const longDate = (d: Day) => `${WEEKDAYS[weekday(d)]} ${shortDate(d)}`;

/** Local "17 Nov 2026" of an instant (ms). */
export function dateOfMs(ms: number): string {
  const d = new Date(ms);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

export interface Tick { index: number; label: string }

/**
 * Date ticks along a daily series: years ("2025") over 800 days, month starts ("Nov") over 70, else Mondays ("16 Nov").
 * At most about `max`, picked by the calendar, so a window sliding over the days keeps its ticks.
 */
export function dateTicks(days: Day[], max = 8): Tick[] {
  const n = days.length;
  const every = (step: number) => Math.max(1, Math.ceil(n / step / max));
  const yearly = n > 800;
  const monthly = n > 70;
  // months in twelfths of a year, so January is always one
  const k = yearly ? every(365) : monthly ? ([1, 2, 3, 4, 6].find((m) => m >= every(30)) ?? 12) : every(7);
  const ticks: Tick[] = [];
  days.forEach((d, index) => {
    const [y, m, dd] = parts(d);
    if (yearly) {
      if (m === 1 && dd === 1 && y % k === 0) ticks.push({ index, label: String(y) });
    } else if (monthly) {
      if (dd === 1 && (m - 1) % k === 0) ticks.push({ index, label: MONTHS[m - 1] });
    } else if (weekday(d) === 1 && Math.floor(Date.UTC(y, m - 1, dd) / WEEK_MS) % k === 0) ticks.push({ index, label: shortDate(d) });
  });
  return ticks;
}
const WEEK_MS = 7 * 86_400_000;

// ---- durations ----

/** Effort duration for power bests and the curve: "5 s", "1 min", "1 min 30", "20 min", "1 h", "1 h 30". */
export function durationLabel(s: number): string {
  if (s < 60) return `${s} s`;
  if (s < 3600) {
    const m = Math.floor(s / 60);
    const r = s % 60;
    return r ? `${m} min ${String(r).padStart(2, "0")}` : `${m} min`;
  }
  const h = Math.floor(s / 3600);
  const m = Math.round((s % 3600) / 60);
  return m ? `${h} h ${String(m).padStart(2, "0")}` : `${h} h`;
}

/** Hours as "6 h 20" / "45 min". */
export function hoursLabel(h: number): string {
  const m = Math.round(h * 60);
  if (m < 60) return `${m} min`;
  return m % 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}` : `${m / 60} h`;
}

/** Ticks of the log power-curve axis, up to `maxS`. */
export const CURVE_TICKS = [1, 5, 15, 60, 300, 1200, 3600, 10800];
export function curveTicks(maxS: number): number[] {
  return CURVE_TICKS.filter((t) => t <= maxS);
}
/** Short axis label: "1s", "5s", "1m", "20m", "1h", "3h". */
export function curveTickLabel(s: number): string {
  return s < 60 ? `${s}s` : s < 3600 ? `${s / 60}m` : `${s / 3600}h`;
}

/** The power bests shown on the activity detail, in this order (only those present). */
export const KEY_BESTS = [5, 60, 300, 1200, 3600];
export function pickBests(bests: Best[] | null | undefined, durations: number[] = KEY_BESTS): Best[] {
  if (!bests) return [];
  return durations.flatMap((d) => bests.filter((b) => b.durationS === d));
}

// ---- bands ----

export interface BandInfo { label: string; color: string; hint: string }

/** Colours of the bands: CSS variables so light mode follows. */
const C = { muted: "var(--muted)", ok: "var(--primary)", warn: "var(--warn)", bad: "var(--bad)", accent: "var(--primary)", teal: ZONES[1].color };

export const FORM_BANDS: Record<FormBand, BandInfo> = {
  transition: { label: "Transition", color: C.muted, hint: "Very fresh: fitness is fading (Form above +20 %)" },
  fresh: { label: "Fresh", color: C.teal, hint: "Ready to race or test (Form +5 to +20 %)" },
  neutral: { label: "Neutral", color: C.muted, hint: "Grey zone (Form −10 to +5 %)" },
  optimal: { label: "Optimal", color: C.ok, hint: "Productive training load (Form −35 to −10 %)" },
  overreaching: { label: "High risk", color: C.bad, hint: "Overreaching: rest soon (Form below −35 %)" },
};

export const POLAR_MODELS: Record<PolarModel, string> = {
  polarized: "Polarized",
  pyramidal: "Pyramidal",
  threshold: "Threshold",
  other: "Mixed",
};

/** Seiler zones 1–3: names, colours from the shared zone palette (D-31) and target shares in %. */
export const SEILER = [
  { name: "Easy", detail: "Z1–Z2", color: ZONES[1].color, target: [75, 90] as [number, number] },
  { name: "Moderate", detail: "Z3–Z4", color: ZONES[2].color, target: [0, 10] as [number, number] },
  { name: "Hard", detail: "Z5–Z6", color: ZONES[4].color, target: [10, 20] as [number, number] },
];

/** Where a share stands against its target range. */
export function vsRange(pct: number, [lo, hi]: [number, number]): "below" | "in" | "above" {
  return pct < lo ? "below" : pct > hi ? "above" : "in";
}

// ---- numbers ----

/** Signed number with a real minus: "+5", "−12", "0". */
export function signed(v: number, digits = 0): string {
  const s = Math.abs(v).toFixed(digits);
  if (Number(s) === 0) return s;
  return `${v > 0 ? "+" : "−"}${s}`;
}

// ---- units and goals ----

/** km → the user's unit. */
export const kmIn = (km: number, u: Units) => (u === "mi" ? km / KM_PER_MI : km);
/** The user's unit → km. */
export const kmFrom = (v: number, u: Units) => (u === "mi" ? v * KM_PER_MI : v);

export interface GoalView { kind: GoalProgress["kind"]; label: string; done: string; target: string; pct: number; reached: boolean }

/** A goal bar: label, "done / target" in the user's unit, width 0–100. */
export function goalView(g: GoalProgress, u: Units): GoalView {
  const pct = Math.max(0, Number.isFinite(g.pct) ? g.pct : 0);
  const base = { kind: g.kind, pct: Math.min(100, pct), reached: pct >= 100 };
  switch (g.kind) {
    case "distance": {
      const unit = u === "mi" ? "mi" : "km";
      return { ...base, label: "Distance", done: `${Math.round(kmIn(g.done, u))}`, target: `${Math.round(kmIn(g.target, u))} ${unit}` };
    }
    case "time":
      return { ...base, label: "Time", done: hoursLabel(g.done), target: hoursLabel(g.target) };
    case "tss":
      return { ...base, label: "Load", done: `${Math.round(g.done)}`, target: `${Math.round(g.target)} TSS` };
  }
}

// ---- the window of a chart that scrolls (D-59, panZoom.ts) ----

/** What is shown: the fitness chart's days, a ride's seconds or bars, in indexes of the series: `end` = the right edge, `length` = how many. Fractions slide smoothly. */
export interface FitWindow { end: number; length: number }

/** Six weeks. */
export const FIT_DAYS = 42;
export const MIN_FIT_DAYS = 14;

/** The window kept inside a series of `total` points, at least `min` of them. */
export function clampWindow(w: FitWindow, total: number, min = MIN_FIT_DAYS): FitWindow {
  const length = Math.min(total, Math.max(min, w.length));
  return { end: Math.max(length - 1, Math.min(total - 1, w.end)), length };
}

/** Six weeks around today, the `actual`-th day: the plan's days ahead take up to a quarter. */
export const homeWindow = (actual: number, total: number): FitWindow =>
  clampWindow({ end: actual - 1 + Math.floor(FIT_DAYS / 4), length: FIT_DAYS }, total);

/** Moved by `by` points (negative = back in time). */
export const panWindow = (w: FitWindow, by: number, total: number, min = MIN_FIT_DAYS): FitWindow =>
  clampWindow({ end: w.end + by, length: w.length }, total, min);

/** `scale` times as many points; the one at `at` (0 = left edge, 1 = right) stays where it is. */
export function zoomWindow(w: FitWindow, scale: number, at: number, total: number, min = MIN_FIT_DAYS): FitWindow {
  const { length } = clampWindow({ ...w, length: w.length * scale }, total, min);
  return clampWindow({ end: w.end + (1 - at) * (length - w.length), length }, total, min);
}

/** First and last whole days in view. */
export const daysIn = (w: FitWindow): [number, number] => [Math.max(0, Math.ceil(w.end - w.length + 1)), Math.floor(w.end)];

/** "Mar 2021 – Jun 2021", or "Jun 2021" within a month. */
export function spanLabel(from: Day, to: Day): string {
  const label = (d: Day) => `${MONTHS[parts(d)[1] - 1]} ${parts(d)[0]}`;
  return label(from) === label(to) ? label(to) : `${label(from)} – ${label(to)}`;
}

/** Padded y-domain [lo, hi] over the values (lo ≤ 0 ≤ hi kept when `withZero`). */
export function domain(values: number[], withZero = true, pad = 0.08): [number, number] {
  const finite = values.filter(Number.isFinite);
  let lo = finite.length ? Math.min(...finite) : 0;
  let hi = finite.length ? Math.max(...finite) : 1;
  if (withZero) {
    lo = Math.min(0, lo);
    hi = Math.max(0, hi);
  }
  if (hi === lo) hi = lo + 1;
  const p = (hi - lo) * pad;
  return [lo < 0 || !withZero ? lo - p : lo, hi + p];
}

// ---- activities ----

export const SPORTS: Record<Sport, string> = {
  indoorCycling: "Indoor ride",
  cycling: "Road ride",
  gravelCycling: "Gravel ride",
  mountainBiking: "MTB ride",
  running: "Run",
  walking: "Walk",
  swimming: "Swim",
  strength: "Strength",
  other: "Activity",
};

/** Seconds per zone → shares in % (0 when there is no time). */
export function shares(seconds: readonly number[]): number[] {
  const total = seconds.reduce((a, b) => a + b, 0);
  return seconds.map((s) => (total > 0 ? (s / total) * 100 : 0));
}

/** Percentage label: "<1 %" for tiny non-zero shares. */
export const pctLabel = (p: number) => (p > 0 && p < 1 ? "<1 %" : `${Math.round(p)} %`);

/** The fitness series followed by the plan's projection (days after the last actual day only).
 *  `actual` = how many leading entries are real (drawn solid; the rest dashed). */
export function withProjection(fitness: Fitness[], projection: Fitness[] | null | undefined): { series: Fitness[]; actual: number } {
  const last = fitness.at(-1)?.date ?? "";
  const ahead = (projection ?? []).filter((p) => p.date > last);
  return { series: [...fitness, ...ahead], actual: fitness.length };
}
