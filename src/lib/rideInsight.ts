// What a ride taught: its efforts and its verdict. Types mirror
// src-tauri/src/insights.rs and velo-core/src/analytics/{efforts,verdict}.rs by hand.
import { invoke } from "@tauri-apps/api/core";
import { tzOffsetMin } from "./analytics";

/** Samples `start`..`end` (exclusive); `riddenS` 0 = a planned effort left out, `avgW` null = that, or no power. */
export interface Effort {
  start: number; end: number; riddenS: number; plannedS: number | null;
  avgW: number | null; targetW: number | null; maxHr: number | null;
}
export interface Efforts {
  source: "plan" | "laps" | "power";
  list: Effort[];
  /** Indices of the efforts that matter: all but the short ones of a warm-up. */
  main: number[];
}
export interface Verdict { headline: string; facts: string[] }
export interface RideInsight { efforts: Efforts | null; verdict: Verdict | null }

export const rideInsight = (id: string) => invoke<RideInsight>("ride_insight", { id, tzOffsetMin: tzOffsetMin() });

/** An effort's length as one says it: "30 s", "3 min", "7 min 15" (to 5 s from 45 s on, to 15 s from two minutes on). */
export function effortLength(s: number): string {
  const step = s >= 120 ? 15 : s >= 45 ? 5 : 1;
  const r = Math.round(s / step) * step;
  const [m, rest] = [Math.floor(r / 60), r % 60];
  return m === 0 ? `${rest} s` : rest === 0 ? `${m} min` : `${m} min ${String(rest).padStart(2, "0")}`;
}

/** Under the plan, as the step table judges it (D-55): by more than 10 W and 5 %. */
export const isUnder = (avgW: number | null, targetW: number | null) =>
  avgW != null && targetW != null && targetW - avgW > Math.max(10, targetW * 0.05);

/** A line of the list: one effort, or a set of short ones. */
export interface EffortRow { label: string; watts: number | null; target: number | null; hr: number | null; under: boolean; ridden: boolean }

/** More efforts than this are shown set by set. */
const MAX_ROWS = 10;

const mean = (v: number[]) => (v.length ? v.reduce((a, b) => a + b, 0) / v.length : null);
const present = (v: (number | null)[]) => v.filter((x): x is number => x != null);

const length = (x: Effort) => x.plannedS ?? x.riddenS;
const alike = (a: number, b: number) => Math.abs(a - b) <= 0.1 * Math.max(a, b);

/** The efforts one by one, by their length when it varies; or by set when there are many: a set ends at a
 *  rest twice the usual one, or where the length changes. */
export function effortRows(e: Efforts): EffortRow[] {
  const main = e.main.map((i) => e.list[i]);
  if (main.length <= MAX_ROWS) {
    const same = main.every((x) => alike(length(x), length(main[0])));
    return main.map((x, i) => ({ label: same ? String(i + 1) : effortLength(length(x)), watts: x.avgW, target: x.targetW, hr: x.maxHr, under: isUnder(x.avgW, x.targetW), ridden: x.riddenS > 0 }));
  }
  const ridden = main.filter((x) => x.riddenS > 0);
  const rests = ridden.slice(1).map((x, i) => x.start - ridden[i].end);
  const usual = [...rests].sort((a, b) => a - b)[Math.floor(rests.length / 2)] ?? 0;
  const sets: Effort[][] = [];
  ridden.forEach((x, i) => {
    if (!i || rests[i - 1] > Math.max(usual * 2, usual + 30) || !alike(length(x), length(ridden[i - 1]))) sets.push([]);
    sets[sets.length - 1].push(x);
  });
  return sets.map((s) => {
    const [watts, target] = [mean(present(s.map((x) => x.avgW))), mean(present(s.map((x) => x.targetW)))];
    return { label: setLabel(s), watts, target, hr: mean(present(s.map((x) => x.maxHr))), under: isUnder(watts, target), ridden: true };
  });
}

/** How full a row's bar is (0 to 1): the planned power fills it, or the strongest row without a plan. */
export function effortFill(r: EffortRow, rows: EffortRow[]): number {
  if (r.watts == null) return 0;
  return Math.min(1, r.watts / Math.max(1, r.target ?? Math.max(...rows.map((x) => x.watts ?? 0))));
}

/** The watts over or under the plan: "+12 W", "−33 W", "0 W"; null without a plan. */
export function effortDiff(r: EffortRow): string | null {
  if (r.watts == null || r.target == null) return null;
  const d = Math.round(r.watts) - Math.round(r.target);
  return `${d > 0 ? "+" : d < 0 ? "−" : ""}${Math.abs(d)} W`;
}

/** What a full bar stands for. */
export function effortsNote(rows: EffortRow[]): string | null {
  const targets = new Set(rows.flatMap((r) => (r.target == null ? [] : [Math.round(r.target)])));
  if (targets.size) return `A full bar is the planned ${targets.size === 1 ? `${[...targets][0]} W` : "power"}`;
  return rows.length > 1 ? "A full bar is the strongest one" : null;
}

/** "6 × 3 min", or "10 min" for one alone. */
function setLabel(s: Effort[]): string {
  const middle = effortLength(s.map(length).sort((a, b) => a - b)[Math.floor(s.length / 2)]);
  return s.length === 1 ? middle : `${s.length} × ${middle}`;
}

/** "6 × 3 min", "2 × 10 min and 6 × 1 min", "3 efforts" when they are of all lengths, "1 effort of 20 min". */
export function effortsTitle(e: Efforts): string {
  const main = e.main.map((i) => e.list[i]);
  if (main.length === 1) return `1 effort of ${effortLength(length(main[0]))}`;
  const groups: Effort[][] = [];
  for (const x of [...main].sort((a, b) => length(b) - length(a))) {
    const last = groups[groups.length - 1];
    if (last && alike(length(x), length(last[0]))) last.push(x);
    else groups.push([x]);
  }
  return groups.length > 2 || groups.length === main.length ? `${main.length} efforts` : groups.map(setLabel).join(" and ");
}
