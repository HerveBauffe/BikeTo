// Dated FTP / max HR / LTHR history (D-50): typed wrappers for `src-tauri/src/thresholds.rs`
// and the pure helpers behind the Settings history list (tested in thresholds.test.ts).
import { invoke } from "@tauri-apps/api/core";
import { dayOf, tzOffsetMin, type Day } from "./analytics";
import { commitNumber } from "./rider";

export type Metric = "ftp" | "maxHr" | "lthr";
export type ThresholdSource = "manual" | "garmin" | "ftpTest";

/** `threshold/{id}`: the value applies from `from` until the next entry. */
export interface Threshold {
  id: string;
  updatedAt: number;
  deleted: boolean;
  metric: Metric;
  value: number;
  from: Day;
  source: ThresholdSource;
  /** Marked by Rust in `threshold_list`: the entry the analysis reads today (same rule as `value_at`). */
  current?: boolean;
}

/** What saving would re-analyse. */
export interface Preview { count: number; since: Day | null }

export const listThresholds = () => invoke<Threshold[]>("thresholds_list", { tzOffsetMin: tzOffsetMin() });
export const previewThreshold = (metric: Metric, value: number, from: Day, id: string | null = null) =>
  invoke<Preview>("threshold_preview", { id, metric, value, from, tzOffsetMin: tzOffsetMin() });
export const saveThreshold = (entry: { id?: string | null; metric: Metric; value: number; from: Day; source?: ThresholdSource }) =>
  invoke<Threshold>("threshold_save", { entry, tzOffsetMin: tzOffsetMin() });
export const deleteThreshold = (id: string) => invoke<null>("threshold_delete", { id, tzOffsetMin: tzOffsetMin() });

/**
 * Labels, units and accepted ranges. The ranges are Rust's table (`Metric::range`, sent with
 * `settings_all` and applied by `applyThresholdRanges`); the values here are only the
 * defaults used before it arrives (and in tests).
 */
export const METRICS: Record<Metric, { label: string; unit: string; min: number; max: number }> = {
  ftp: { label: "FTP", unit: "W", min: 50, max: 600 },
  maxHr: { label: "Max heart rate", unit: "bpm", min: 100, max: 250 },
  lthr: { label: "Threshold heart rate", unit: "bpm", min: 80, max: 250 },
};

export function applyThresholdRanges(r: Partial<Record<Metric, [number, number]>> | undefined | null) {
  if (!r) return;
  for (const m of Object.keys(METRICS) as Metric[]) {
    const v = r[m];
    if (v && Number.isFinite(v[0]) && Number.isFinite(v[1])) [METRICS[m].min, METRICS[m].max] = v;
  }
}

/** Counter that tells a response from an older request apart: `const n = c.next(); … if (c.isLatest(n)) use it`. */
export function requestCounter() {
  let n = 0;
  return { next: () => ++n, isLatest: (k: number) => k === n };
}

/**
 * Why a typed threshold cannot be stored, else null. `value` is what the number field gave
 * (null when empty). `maxHr` is the max HR the value is checked against (LTHR must be below it).
 */
export function fieldProblem(metric: Metric, value: unknown, maxHr: number | null = null): string | null {
  const { label, unit, min, max } = METRICS[metric];
  if (typeof value !== "number" || !Number.isFinite(value) || value < min || value > max) return `${label} must be ${min}–${max} ${unit}.`;
  if (metric === "lthr" && maxHr != null && value >= maxHr) return "Threshold heart rate must be below max heart rate.";
  return null;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "1 Oct", or "1 Oct 2025" when not in `year`. */
export function shortDay(day: Day, year: number = new Date().getFullYear()): string {
  const [y, m, d] = day.split("-").map(Number);
  return `${d} ${MONTHS[m - 1]}${y === year ? "" : ` ${y}`}`;
}

export function sourceLabel(s: ThresholdSource): string {
  return s === "garmin" ? "From Garmin" : s === "ftpTest" ? "FTP test" : "Manual";
}

/** The live entries of one metric, newest "from" first. */
export function entriesOf(all: Threshold[], metric: Metric): Threshold[] {
  return all.filter((e) => e.metric === metric && !e.deleted).sort((a, b) => (a.from < b.from ? 1 : a.from > b.from ? -1 : 0));
}

/** The entry Rust marked current (the one the analysis reads today), for the "current" tag. */
export function currentEntry(all: Threshold[], metric: Metric): Threshold | null {
  return entriesOf(all, metric).find((e) => e.current) ?? null;
}

/** The preview to show among several: the one that re-analyses the most. */
export function biggest(previews: Preview[]): Preview | null {
  return previews.reduce<Preview | null>((m, p) => (p.count > (m?.count ?? 0) ? p : m), null);
}

/** "Re-analyses 12 activities since 1 Oct"; empty when nothing is touched. */
export function reanalysisText(p: Preview, year?: number): string {
  if (p.count <= 0) return "";
  const what = p.count === 1 ? "1 activity" : `${p.count} activities`;
  return `Re-analyses ${what}${p.since ? ` since ${shortDay(p.since, year)}` : ""}`;
}

/** An edited entry, or null when the value is not a complete in-range number or the date is not a date on or before `today`. */
export function validEntry(metric: Metric, value: unknown, from: string, today: Day = dayOf()): { value: number; from: Day } | null {
  const { min, max } = METRICS[metric];
  const v = commitNumber(value, Number.NaN, min, max);
  if (!Number.isFinite(v) || !/^\d{4}-\d{2}-\d{2}$/.test(from) || from > today) return null;
  return { value: Math.round(v), from };
}
