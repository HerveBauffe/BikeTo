// Goals (D-68), for the last 7 days, the month and the year: what Today shows, and the targets the
// settings edit. Rust adds up the progress and the pace. Pure, tested.
import type { Day, GoalKind, GoalPeriod, GoalProgress, GoalsInput, Targets } from "./analytics";
import { hoursLabel, kmFrom, kmIn } from "./dashboardView";
import { distanceUnit, type Units } from "./settings";
import { FT_PER_M, grouped } from "./statsChart";

export const PERIODS: { value: GoalPeriod; label: string }[] = [
  { value: "week", label: "7 days" },
  { value: "month", label: "Month" },
  { value: "year", label: "Year" },
];

export const GOAL_KINDS: { kind: GoalKind; label: string }[] = [
  { kind: "distance", label: "Distance" },
  { kind: "time", label: "Time" },
  { kind: "ascent", label: "Climbing" },
  { kind: "tss", label: "Load" },
];
const labelOf = (k: GoalKind) => GOAL_KINDS.find((x) => x.kind === k)!.label;

/** "Last 7 days", "December", "2026". */
export function periodTitle(p: GoalPeriod, today: Day): string {
  const [y, m] = today.split("-").map(Number);
  if (p === "week") return "Last 7 days";
  return p === "year" ? String(y) : new Date(Date.UTC(y, m - 1, 15)).toLocaleDateString("en", { month: "long", timeZone: "UTC" });
}

export const goalUnit = (k: GoalKind, u: Units) =>
  k === "distance" ? distanceUnit(u) : k === "time" ? "h" : k === "tss" ? "TSS" : u === "mi" ? "ft" : "m";

/** An amount without its unit, except for a time: "1 240", "6 h 20". */
const figure = (k: GoalKind, v: number, u: Units) => (k === "time" ? hoursLabel(v) : grouped(shownValue(k, v, u)));
/** "1 240 km", "6 h 20". */
export const amount = (k: GoalKind, v: number, u: Units) => (k === "time" ? hoursLabel(v) : `${figure(k, v, u)} ${goalUnit(k, u)}`);

/** Stored value (km, hours, m, TSS) → the rider's unit, and back. */
export const shownValue = (k: GoalKind, v: number, u: Units) => (k === "distance" ? kmIn(v, u) : k === "ascent" && u === "mi" ? v * FT_PER_M : v);
export const storedValue = (k: GoalKind, v: number, u: Units) => (k === "distance" ? kmFrom(v, u) : k === "ascent" && u === "mi" ? v / FT_PER_M : v);

export interface GoalView {
  kind: GoalKind;
  label: string;
  done: string;
  target: string;
  /** Width of the bar, 0–100. */
  pct: number;
  reached: boolean;
  /** Against an even pace, shown when asked for: where it would be on the bar (0–100), and in words. */
  pace: { at: number; text: string } | null;
}

export function goalView(g: GoalProgress, u: Units): GoalView {
  const pct = Math.max(0, Number.isFinite(g.pct) ? g.pct : 0);
  return {
    kind: g.kind,
    label: labelOf(g.kind),
    done: figure(g.kind, g.done, u),
    target: amount(g.kind, g.target, u),
    pct: Math.min(100, pct),
    reached: pct >= 100,
    pace: g.pace && { at: Math.min(100, (g.pace.expected / g.target) * 100), text: paceText(g, u) },
  };
}

function paceText(g: GoalProgress, u: Units): string {
  const p = g.pace;
  if (!p) return "";
  if (g.done >= g.target) return "Reached";
  if (p.status === "onPace") return "On pace";
  const by = amount(g.kind, Math.abs(g.done - p.expected), u);
  if (p.status === "ahead") return `${by} ahead`;
  const left = amount(g.kind, g.target - g.done, u);
  return `${by} behind. ${p.perWeek != null ? `${amount(g.kind, p.perWeek, u)} a week gets you there` : `${left} to go, ${p.daysLeft === 1 ? "last day" : `${p.daysLeft} days left`}`}`;
}

export interface GoalGroup { period: GoalPeriod; title: string; goals: GoalView[] }

/** The goals set, by period. */
export function goalGroups(goals: GoalProgress[], today: Day, u: Units): GoalGroup[] {
  return PERIODS.map(({ value }) => ({
    period: value, title: periodTitle(value, today), goals: goals.filter((g) => g.period === value).map((g) => goalView(g, u)),
  })).filter((g) => g.goals.length);
}

// ---- targets, for the settings ----

export const NO_TARGETS: Targets = { distanceKm: null, hours: null, ascentM: null, tss: null };
const FIELD: Record<GoalKind, keyof Targets> = { distance: "distanceKm", time: "hours", ascent: "ascentM", tss: "tss" };

export function targetsOf(g: GoalsInput | null, p: GoalPeriod): Targets {
  if (!g) return NO_TARGETS;
  if (p !== "week") return { ...NO_TARGETS, ...(p === "month" ? g.monthly : g.yearly) };
  return { distanceKm: g.weeklyDistanceKm, hours: g.weeklyHours, ascentM: g.weeklyAscentM ?? null, tss: g.weeklyTss };
}

/** A target in the rider's unit, rounded for its field; null = no goal. */
export function targetShown(t: Targets, k: GoalKind, u: Units): number | null {
  const v = t[FIELD[k]];
  return v == null ? null : k === "time" ? v : Math.round(shownValue(k, v, u));
}

/** The goals with one target changed, `value` in the rider's unit; null or 0 removes it. */
export function withTarget(g: GoalsInput | null, p: GoalPeriod, k: GoalKind, value: number | null, u: Units): GoalsInput {
  const stored = value == null || !(value > 0) ? null : Math.round(storedValue(k, value, u) * 10) / 10;
  const of = (q: GoalPeriod) => (q === p ? { ...targetsOf(g, q), [FIELD[k]]: stored } : targetsOf(g, q));
  const w = of("week");
  return { weeklyDistanceKm: w.distanceKm, weeklyHours: w.hours, weeklyAscentM: w.ascentM, weeklyTss: w.tss, monthly: of("month"), yearly: of("year") };
}

/** "250 km, 10 h a week, 8 000 km a year". */
export function goalsSummary(g: GoalsInput | null, u: Units): string {
  return PERIODS.flatMap(({ value }) => {
    const t = targetsOf(g, value);
    const set = GOAL_KINDS.flatMap(({ kind }) => (t[FIELD[kind]] == null ? [] : [amount(kind, t[FIELD[kind]]!, u)]));
    return set.length ? [`${set.join(", ")} a ${value}`] : [];
  }).join(", ");
}
