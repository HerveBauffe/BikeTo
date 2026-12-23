// The planned workout lined up with a ride (D-55), shaped for display: target blocks behind
// the power line and one row per step. Pure and tested; Rust did the alignment.
import type { Verdict, WorkoutFit } from "./activities";
import { zoneIndex } from "./chart";
import type { ChartSegment } from "./ride";
import { segmentTip } from "./segmentInfo";

/** One ridden stretch of a step: seconds on the activity's sample axis, watts at both ends, zone index. */
export interface TargetPiece { startS: number; endS: number; w0: number; w1: number; zone: number }

const meanLevel = (s: ChartSegment | undefined): number =>
  s?.powerStart == null ? 0.5 : (s.powerStart + (s.powerEnd ?? s.powerStart)) / 2;

/** One piece per ridden stretch; a ramp is cut in proportion to where the piece falls in the ridden step. */
export function targetPieces(fit: WorkoutFit, segments: ChartSegment[]): TargetPiece[] {
  const out: TargetPiece[] = [];
  for (const st of fit.steps) {
    if (st.targetStartW == null) continue;
    const end = st.targetEndW ?? st.targetStartW;
    const total = st.pieces.reduce((s, [a, b]) => s + Math.max(0, b - a), 0);
    if (total <= 0) continue;
    const zone = zoneIndex(meanLevel(segments[st.segment]));
    let done = 0;
    for (const [a, b] of st.pieces) {
      const len = Math.max(0, b - a);
      if (!len) continue;
      const f0 = done / total;
      const f1 = (done + len) / total;
      out.push({
        startS: a, endS: b, zone,
        w0: st.targetStartW + (end - st.targetStartW) * f0,
        w1: st.targetStartW + (end - st.targetStartW) * f1,
      });
      done += len;
    }
  }
  return out;
}

export interface StepRow {
  label: string;
  plannedS: number;
  actualS: number;
  targetW: number | null;
  avgW: number | null;
  verdict: Verdict | null;
}

export function stepRows(fit: WorkoutFit, segments: ChartSegment[]): StepRow[] {
  return fit.steps.map((st) => {
    const s = segments[st.segment];
    return {
      label: s ? segmentTip(s, 0).detail : `Step ${st.segment + 1}`,
      plannedS: st.plannedS,
      actualS: st.actualS,
      targetW: st.targetStartW == null ? null : (st.targetStartW + (st.targetEndW ?? st.targetStartW)) / 2,
      avgW: st.avgW,
      verdict: st.targetStartW == null ? null : st.verdict,
    };
  });
}

/** Whether to show "Couldn't line up the planned workout": a ride that stands for a session (`sessionId` from Rust's pairing, never one that refused it), loading finished, nothing to show; an activity without samples (no FIT here) looks as before. */
export const plannedNote = (sessionId: string | null | undefined, loaded: boolean, planned: unknown, hasSamples: boolean): boolean =>
  !!sessionId && loaded && !planned && hasSamples;

/** "All 9 steps on target", or "7 of 9 steps on target, 1 under, 1 not ridden". Null without targets. */
export function fitSummary(fit: WorkoutFit): string | null {
  const steps = fit.steps.filter((s) => s.targetStartW != null);
  if (!steps.length) return null;
  const count = (v: Verdict) => steps.filter((s) => s.verdict === v).length;
  const hit = count("hit");
  if (hit === steps.length) return hit === 1 ? "On target" : `All ${hit} steps on target`;
  const rest = ([[count("under"), "under"], [count("over"), "over"], [steps.filter((s) => s.actualS <= 0).length, "not ridden"]] as const)
    .filter(([n]) => n > 0)
    .map(([n, word]) => `${n} ${word}`);
  return [`${hit} of ${steps.length} steps on target`, ...rest].join(", ");
}
