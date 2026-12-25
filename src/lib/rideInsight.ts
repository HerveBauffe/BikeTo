// What a ride taught: its efforts, the ride it compares with and its verdict. Types mirror
// src-tauri/src/insights.rs and velo-core/src/analytics/{efforts,compare,verdict}.rs by hand.
import { invoke } from "@tauri-apps/api/core";
import { tzOffsetMin, type Reps } from "./analytics";

/** Samples `start`..`end` (exclusive); `riddenS` 0 = a planned effort left out, `avgW` null = that, or no power. */
export interface Effort {
  start: number; end: number; riddenS: number; plannedS: number | null;
  avgW: number | null; targetW: number | null; maxHr: number | null;
}
export interface Efforts {
  source: "plan" | "laps" | "power";
  list: Effort[];
  /** Indices of the main set: the efforts of one length with the most time. */
  main: number[];
}
export interface RideSide {
  id: string; startTime: number; name: string; movingS: number;
  avgW: number | null; avgHr: number | null; rpe: number | null; reps: Reps | null;
}
export interface Comparison { now: RideSide; then: RideSide; says: string | null }
export interface Verdict { headline: string; facts: string[] }
export interface RideInsight { efforts: Efforts | null; comparison: Comparison | null; verdict: Verdict | null }

export const rideInsight = (id: string) => invoke<RideInsight>("ride_insight", { id, tzOffsetMin: tzOffsetMin() });
export const rideCompare = (id: string, other: string) => invoke<Comparison>("ride_compare", { id, other, tzOffsetMin: tzOffsetMin() });

/** An effort's length as one says it: "30 s", "3 min", "7 min 15" (long ones to 15 s). */
export function effortLength(s: number): string {
  const r = s >= 120 ? Math.round(s / 15) * 15 : s;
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

/** The main efforts one by one, or by set when there are many: a set ends at a rest twice the usual one. */
export function effortRows(e: Efforts): EffortRow[] {
  const main = e.main.map((i) => e.list[i]);
  if (main.length <= MAX_ROWS) {
    return main.map((x, i) => ({ label: String(i + 1), watts: x.avgW, target: x.targetW, hr: x.maxHr, under: isUnder(x.avgW, x.targetW), ridden: x.riddenS > 0 }));
  }
  const ridden = main.filter((x) => x.riddenS > 0);
  const rests = ridden.slice(1).map((x, i) => x.start - ridden[i].end);
  const usual = [...rests].sort((a, b) => a - b)[Math.floor(rests.length / 2)] ?? 0;
  const sets: Effort[][] = [];
  ridden.forEach((x, i) => {
    if (!i || rests[i - 1] > Math.max(usual * 2, usual + 30)) sets.push([]);
    sets[sets.length - 1].push(x);
  });
  return sets.map((s) => {
    const [watts, target] = [mean(present(s.map((x) => x.avgW))), mean(present(s.map((x) => x.targetW)))];
    return { label: `${s.length} × ${effortLength(s[0].riddenS)}`, watts, target, hr: mean(present(s.map((x) => x.maxHr))), under: isUnder(watts, target), ridden: true };
  });
}

/** "6 × 3 min", "3 efforts" when their lengths differ, "1 effort of 20 min". */
export function effortsTitle(e: Efforts): string {
  const main = e.main.map((i) => e.list[i]);
  const s = (x: Effort) => x.plannedS ?? x.riddenS;
  if (main.length === 1) return `1 effort of ${effortLength(s(main[0]))}`;
  const lengths = main.map(s);
  const same = Math.max(...lengths) - Math.min(...lengths) <= 0.1 * Math.max(...lengths);
  return same ? `${main.length} × ${effortLength([...lengths].sort((a, b) => a - b)[Math.floor(lengths.length / 2)])}` : `${main.length} efforts`;
}

/** The rows of the comparison: a label, then, now. Rows without both figures are left out. */
export function compareRows(c: Comparison): { label: string; then: string; now: string }[] {
  const { now, then } = c;
  const w = (v: number | null | undefined) => (v == null ? null : `${Math.round(v)} W`);
  const n = (v: number | null | undefined) => (v == null ? null : String(Math.round(v)));
  const alike = now.reps && then.reps;
  const rows: [string, string | null, string | null][] = alike
    ? [
        ["Efforts", `${then.reps!.count} × ${effortLength(then.reps!.lengthS)}`, `${now.reps!.count} × ${effortLength(now.reps!.lengthS)}`],
        ["Power", w(then.reps!.watts), w(now.reps!.watts)],
        ["Peak heart rate", n(then.reps!.maxHr), n(now.reps!.maxHr)],
      ]
    : [
        ["Time", hours(then.movingS), hours(now.movingS)],
        ["Average power", w(then.avgW), w(now.avgW)],
        ["Average heart rate", n(then.avgHr), n(now.avgHr)],
      ];
  rows.push(["Effort", then.rpe == null ? null : `${then.rpe}/10`, now.rpe == null ? null : `${now.rpe}/10`]);
  return rows.filter((r): r is [string, string, string] => r[1] != null && r[2] != null).map(([label, t, o]) => ({ label, then: t, now: o }));
}

const hours = (s: number) => {
  const m = Math.round(s / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}`;
};
