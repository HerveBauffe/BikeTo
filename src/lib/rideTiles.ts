// Ride screen tile text (display only).
import { clock } from "./format";
import type { RideState } from "./ride";

/** The time tile: always the time ridden (skips don't move it); a workout shows what's left of it. */
export function timeTile(st: RideState | null | undefined, openEnded: boolean, durationS: number): { label: string; value: string; sub: string } {
  const value = clock(st?.movingS ?? 0);
  return openEnded
    ? { label: "Riding", value, sub: `total ${clock(st?.totalS ?? 0)}` }
    : { label: "Elapsed", value, sub: `${clock(st?.workoutRemainingS ?? durationS)} left` };
}

export interface PowerGap {
  state: "on" | "under" | "over";
  /** "on target", "12 W under". */
  text: string;
  /** Where the power sits on the gauge (%); 50 is the target. */
  pos: number;
  /** Half the width of the on-target band, on the same scale. */
  band: number;
}

/** Power against its target, on a gauge of ±20 %. On target within 5 %, and at least 10 W. */
export function powerGap(power: number | null, target: number | null): PowerGap | null {
  if (power == null || !target) return null;
  const tol = Math.max(10, target * 0.05);
  const gap = Math.round(power) - target;
  const scale = 50 / (target * 0.2);
  const state = Math.abs(gap) <= tol ? "on" : gap < 0 ? "under" : "over";
  return {
    state,
    text: state === "on" ? "on target" : `${Math.abs(gap)} W ${state}`,
    pos: Math.min(100, Math.max(0, 50 + gap * scale)),
    band: Math.min(50, tol * scale),
  };
}
