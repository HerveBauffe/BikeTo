// The power radar (D-66): twelve durations around a circle, in three groups.
import type { CurvePoint } from "./analytics";
import { ZONES } from "./chart";

export type RadarGroup = "sprint" | "attack" | "climb";
export const RADAR_GROUPS: { id: RadarGroup; label: string; range: string; color: string; durations: number[] }[] = [
  { id: "sprint", label: "Sprint", range: "15 s to 1 min", color: ZONES[5].color, durations: [15, 30, 60] },
  { id: "attack", label: "Attack", range: "2 to 10 min", color: ZONES[4].color, durations: [120, 180, 300, 600] },
  { id: "climb", label: "Climb", range: "15 min to 1 h", color: ZONES[3].color, durations: [900, 1200, 1800, 2700, 3600] },
];
export const RADAR_DURATIONS = RADAR_GROUPS.flatMap((g) => g.durations);

/** About the best riders' W/kg (s, W/kg). Only its shape counts: it puts a sprint and an hour on one scale. */
const REFERENCE: [number, number][] = [[5, 24], [60, 11.5], [300, 7.6], [3600, 6.4]];

/** The reference at `s`, straight between its points on log axes. */
export function reference(s: number): number {
  const i = Math.max(1, REFERENCE.findIndex(([t]) => t >= s));
  const [[t0, p0], [t1, p1]] = [REFERENCE[i - 1], REFERENCE[i]];
  return p0 * (p1 / p0) ** (Math.log(s / t0) / Math.log(t1 / t0));
}

export interface Spoke {
  durationS: number;
  group: RadarGroup;
  best: CurvePoint | null;
  recent: CurvePoint | null;
  /** Radius 0–1: the rider's strongest duration reaches 1. */
  bestR: number;
  recentR: number;
}

/** The spokes, or null with too few best efforts to draw a shape. */
export function radar(curve: CurvePoint[], recent: CurvePoint[]): Spoke[] | null {
  const at = (pts: CurvePoint[], s: number) => pts.find((p) => p.durationS === s) ?? null;
  const rel = (p: CurvePoint | null) => (p ? p.watts / reference(p.durationS) : 0);
  const top = Math.max(...RADAR_DURATIONS.map((s) => rel(at(curve, s))));
  if (RADAR_DURATIONS.filter((s) => at(curve, s)).length < 3) return null;
  return RADAR_GROUPS.flatMap((g) => g.durations.map((durationS) => {
    const [b, r] = [at(curve, durationS), at(recent, durationS)];
    return { durationS, group: g.id, best: b, recent: r, bestR: rel(b) / top, recentR: rel(r) / top };
  }));
}

/** How near the last weeks come to the best ever over a group, in %; null without a recent effort. */
export function groupPct(spokes: Spoke[], group: RadarGroup): number | null {
  const s = spokes.filter((k) => k.group === group && k.best && k.recent);
  return s.length ? (s.reduce((a, k) => a + k.recent!.watts / k.best!.watts, 0) / s.length) * 100 : null;
}

/** The point of a circle at `turn` (0 = top, clockwise, 1 = round). */
export const onCircle = (c: number, r: number, turn: number): [number, number] =>
  [c + r * Math.sin(turn * 2 * Math.PI), c - r * Math.cos(turn * 2 * Math.PI)];

export function polygon(c: number, r: number, radii: number[]): string {
  return radii.map((v, i) => onCircle(c, r * v, i / radii.length).map((n) => n.toFixed(1)).join(",")).join(" ");
}

/** An arc from `a` to `b` turns, to be stroked. */
export function arc(c: number, r: number, a: number, b: number): string {
  const p = (t: number) => onCircle(c, r, t).map((n) => n.toFixed(2)).join(",");
  return `M${p(a)}A${r},${r} 0 ${b - a > 0.5 ? 1 : 0} 1 ${p(b)}`;
}
