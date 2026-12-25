// Typed wrappers around the analytics commands (D-33)
// and a few pure helpers (tested). Types mirror velo-core/src/analytics/*.rs and
// src-tauri/src/analytics.rs (serde camelCase) by hand: keep them in sync.
// Dates are local days "YYYY-MM-DD"; `tzOffsetMin` = minutes EAST of UTC.
import { invoke } from "@tauri-apps/api/core";
import type { Activity } from "./activities";

/** Local calendar day, "YYYY-MM-DD". */
export type Day = string;

// ---- per-ride analysis (stored on the activity) ----

export interface Best { durationS: number; watts: number }

/** velo_core::analytics::efforts::Reps: a main set in short; `zone` 0 = Z1, `maxHr` the mean of the efforts' peaks. */
export interface Reps { count: number; lengthS: number; watts: number; zone: number; maxHr: number | null }

/** velo_core::analytics::RideAnalysis. */
export interface RideAnalysis {
  version: number;
  hrTss: number | null;
  /** Mean-max power at fixed durations (only those ≤ the ride's length); empty without power. */
  powerBests: Best[];
  /** Seconds in power zones Z1–Z6 (D-29) at the ride's FTP; null without power or FTP. */
  zoneS: [number, number, number, number, number, number] | null;
  /** Seconds in the HR zones Z1–Z5 (D-51); null without HR data. */
  hrZoneS?: [number, number, number, number, number] | null;
  /** Seconds in Seiler zones 1–3 (power if possible, else HR: Z1+Z2, Z3, Z4+Z5). */
  seilerS: [number, number, number] | null;
  /** `seilerS` came from heart rate. */
  hrSource: boolean;
  /** Metres climbed, from the FIT file; null without altitude. */
  ascentM?: number | null;
  /** The ride's repeated efforts, found in its power; missing when nothing stands out. */
  reps?: Reps | null;
  /** Watts per heartbeat in the steady parts. */
  aerobic?: number | null;
  /** Mean-max power once 1,000 and 1,500 kJ are done; missing when the ride is shorter. */
  bestsAfter1000?: Best[];
  bestsAfter1500?: Best[];
  /** The rider's values in the FIT file. */
  rider?: { ftpW: number | null; maxHr: number | null; lthrBpm: number | null; weightKg: number | null };
}

// ---- dashboard ----

export type FormBand = "transition" | "fresh" | "neutral" | "optimal" | "overreaching";

export interface Fitness { date: Day; load: number; ctl: number; atl: number; tsb: number }

export interface FormNow {
  ctl: number;
  atl: number;
  /** Form going into today. */
  tsb: number;
  /** Form % going into today: `tsb` as a share of CTL (floored at 20). */
  formPct: number;
  band: FormBand;
  /** CTL today − CTL 7 days ago. */
  rampPerWeek: number;
}

export interface WeekSummary { start: Day; load: number; movingS: number; distanceM: number; activities: number }

export interface RestDays { last7: number; last28: number; daysSinceLast: number | null }

export type PolarModel = "polarized" | "pyramidal" | "threshold" | "other";
export interface Polarization {
  /** Seconds in Seiler zones 1–3. */
  seconds: [number, number, number];
  /** Shares in % (0–100). */
  pct: [number, number, number];
  /** Polarization index (Treff); null when undefined. */
  index: number | null;
  model: PolarModel;
  /** Seconds counted from heart rate (no power). */
  hrBasedS: number;
}

export interface CurvePoint { durationS: number; watts: number; activityId: string; startTime: number }
export interface CpModel { cpW: number; r2: number }

export type GoalKind = "distance" | "time" | "ascent" | "tss";
/** The last 7 days incl. today, or the calendar month or year under way. */
export type GoalPeriod = "week" | "month" | "year";
/** Against the same amount every day (`expected` by last night); `perWeek` = what each week left needs,
 *  null once reached or under 7 days before the end. */
export interface GoalPace { expected: number; status: "ahead" | "onPace" | "behind"; daysLeft: number; perWeek: number | null }
/** `target`/`done` in km, hours, m or TSS (rides only, but any activity for TSS); `pct` 0–100+. No pace for the week. */
export interface GoalProgress { period: GoalPeriod; kind: GoalKind; target: number; done: number; pct: number; pace: GoalPace | null }

export type Metric = "form" | "ramp" | "monotony" | "strain" | "restDays";
export type Status = "low" | "good" | "caution" | "high";
/** velo_core::analytics::Insight (D-57): a load metric judged against its optimal range. */
export interface Insight {
  metric: Metric;
  /** Null when the metric can't be computed. */
  value: number | null;
  /** Strain only: the rider's usual week (mean of the last 12); null under 4 weeks of history. */
  reference: number | null;
  /** Form only: Form % going into today. */
  pct: number | null;
  status: Status | null;
}

export interface Dashboard {
  today: Day;
  fitness: Fitness[];
  form: FormNow | null;
  /** The ISO weeks (Monday start) of the range asked for, 12 at least, oldest first. */
  weeks: WeekSummary[];
  monotony: number | null;
  strain: number | null;
  rest: RestDays;
  /** Last 28 days. */
  polarization: Polarization;
  curve: CurvePoint[];
  curve90: CurvePoint[];
  /** The last eight weeks. */
  curve56: CurvePoint[];
  /** From `curve90`. */
  cp: CpModel | null;
  goals: GoalProgress[];
  /** The day of each activity in range without any load, oldest first. */
  missingDays: Day[];
  /** One per metric, in `Metric` order. */
  insights: Insight[];
  /** Plan: today, then each day up to 6 weeks ahead or the active plan's end,
   *  CTL/ATL continued with the planned load (draw dashed after today). Empty without an active plan. */
  projection: Fitness[];
  /** The active plan's weeks among `weeks`: their TSS targets; for the current one, ridden + still to ride. */
  plannedWeeks: PlannedWeekTss[];
  /** Watts for a given heart rate over the last year; null without enough steady rides. */
  aerobic: Aerobic | null;
  /** Best power fresh and once tired, over the last year; null with too few long rides. */
  fatigue: Fatigue | null;
  /** The years with power, newest first. */
  curveYears: number[];
}

/** W at `Aerobic.bpm` over the six weeks up to `date`; null with under 3 rides. */
export interface AerobicPoint { date: Day; indoor: number | null; outdoor: number | null }
export interface Aerobic {
  bpm: number;
  /** Weekly over the last year, today last. */
  points: AerobicPoint[];
  /** Where `nowW` and `before` are from. */
  indoors: boolean;
  nowW: number;
  /** A year ago, else as far back as there is a figure. */
  before: [Day, number] | null;
}
export interface FatigueRow { durationS: number; freshW: number; after1000W: number; after1500W: number | null }
/** `rides` = those past 1,000 kJ; `minutes` = the time 1,000 kJ usually takes. */
export interface Fatigue { rows: FatigueRow[]; rides: number; minutes: number }

/** Planned TSS of one week (Monday `start`). */
export interface PlannedWeekTss { start: Day; tss: number }

// ---- stats (velo_core::analytics::stats, D-58) ----

export type SportFilter = "cycling" | "outdoor" | "indoor" | "running" | "walking" | "all";
export interface Totals { movingS: number; distanceM: number; ascentM: number; count: number }
/** `start` = Monday. */
export interface WeekTotal { start: Day; totals: Totals }
/** `month` 1–12. */
export interface MonthTotal { year: number; month: number; totals: Totals }
/** `previous` = the year before, up to the same date when `toDate` (the current year). */
export interface YearRow { year: number; totals: Totals; previous: Totals | null; toDate: boolean }
/** Cumulative totals by day of the year (1–366), at each day with an activity. */
export interface YearCurve { year: number; points: [number, Totals][] }
export interface Stats {
  /** The filters with any activity. */
  filters: SportFilter[];
  /** From the first activity's week to today's, oldest first, without holes. */
  weeks: WeekTotal[];
  months: MonthTotal[];
  /** Newest first, as `curves`. */
  years: YearRow[];
  curves: YearCurve[];
}

// ---- records ----

/** One period's targets; null = no goal. */
export interface Targets { distanceKm: number | null; hours: number | null; ascentM: number | null; tss: number | null }
/** `settings/goals` (D-68). */
export interface Goals {
  updatedAt: number;
  weeklyDistanceKm: number | null; weeklyHours: number | null; weeklyAscentM: number | null; weeklyTss: number | null;
  monthly: Targets;
  yearly: Targets;
}
export type GoalsInput = Omit<Goals, "updatedAt">;

// ---- command results ----

export interface ImportFailure { file: string; error: string }
export interface ImportReport {
  imported: Activity[];
  /** File names skipped as duplicates. */
  duplicates: string[];
  failed: ImportFailure[];
}

/** `activity_analysis`: the stored analysis and the 1 Hz series decoded from the activity's FIT (empty without a file). */
export interface ActivityAnalysis {
  analysis: RideAnalysis | null;
  power: (number | null)[];
  hr: (number | null)[];
  cadence: (number | null)[];
  /** The rider's weight that day; null when no ride around it has one. */
  weightKg: number | null;
}

// ---- commands ----

/** Minutes EAST of UTC (Paris winter = 60), as the analytics commands expect. */
export const tzOffsetMin = (date: Date = new Date()) => -date.getTimezoneOffset();

export const dashboard = (rangeDays: number, tz: number = tzOffsetMin()) =>
  invoke<Dashboard>("analytics_dashboard", { tzOffsetMin: tz, rangeDays });
export const analyticsStats = (filter: SportFilter, tz: number = tzOffsetMin()) =>
  invoke<Stats>("analytics_stats", { filter, tzOffsetMin: tz });
export const activityAnalysis = (id: string) => invoke<ActivityAnalysis>("activity_analysis", { id, tzOffsetMin: tzOffsetMin() });
/** A ride drawn small: power as a fraction of FTP, or heart rate as a share (0–1) of the reserve; `zone` 0 = Z1. */
export interface RideProfile { fromHr: boolean; steps: ({ level: number; zone: number } | null)[] }
/** By activity id; rides without a file or data are left out. */
export const rideProfiles = (ids: string[]) => invoke<Record<string, RideProfile>>("ride_profiles", { ids, tzOffsetMin: tzOffsetMin() });
/** Open the file picker (multiple `.fit`; Android: system picker) and import. Cancelling gives an empty report. */
export const importPick = () => invoke<ImportReport>("activity_import_pick");
/** Store the goals (0 or null clears one). */
export const goalsSet = (goals: GoalsInput) => invoke<Goals>("goals_set", { goals });

// ---- helpers ----

const pad = (n: number) => String(n).padStart(2, "0");

/** Local day ("YYYY-MM-DD") of an instant, with the given offset (minutes east of UTC). */
export function dayOf(ms: number = Date.now(), tz: number = tzOffsetMin()): Day {
  const d = new Date(ms + tz * 60_000);
  return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
}

/** `day` moved by `n` days. */
export function shiftDay(day: Day, n: number): Day {
  const [y, m, d] = day.split("-").map(Number);
  const t = new Date(Date.UTC(y, m - 1, d + n));
  return `${t.getUTCFullYear()}-${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())}`;
}

/** Day of the year, from 1. */
export function yearDay(day: Day): number {
  const [y, m, d] = day.split("-").map(Number);
  return Math.round((Date.UTC(y, m - 1, d) - Date.UTC(y, 0, 1)) / 86_400_000) + 1;
}

export interface Load { value: number; source: "tss" | "hrTss" }

/** Training load of an activity, as Rust's `Activity::load` (D-33): TSS, else hrTSS, else null. */
export function activityLoad(a: Pick<Activity, "tss" | "analysis">): Load | null {
  const ok = (v: number | null | undefined): v is number => typeof v === "number" && Number.isFinite(v) && v >= 0;
  if (ok(a.tss)) return { value: a.tss, source: "tss" };
  const hr = a.analysis?.hrTss;
  return ok(hr) ? { value: hr, source: "hrTss" } : null;
}

/** One-line summary of an import report ("2 imported, 1 duplicate, 1 failed"). */
export function importSummary(r: ImportReport): string {
  const parts = [`${r.imported.length} imported`];
  if (r.duplicates.length) parts.push(`${r.duplicates.length} duplicate${r.duplicates.length > 1 ? "s" : ""}`);
  if (r.failed.length) parts.push(`${r.failed.length} failed`);
  return parts.join(", ");
}
