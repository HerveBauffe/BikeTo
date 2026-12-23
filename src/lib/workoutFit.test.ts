import { describe, expect, it } from "vitest";
import type { StepFit, WorkoutFit } from "./activities";
import type { ChartSegment } from "./ride";
import { fitSummary, plannedNote, stepRows, targetPieces } from "./workoutFit";

const seg = (startS: number, durationS: number, a: number | null, b: number | null = a): ChartSegment => ({
  startS, durationS, kind: "steady", powerStart: a, powerEnd: b, cadence: null, rep: null,
});
const step = (o: Partial<StepFit>): StepFit => ({
  segment: 0, pieces: [], targetStartW: null, targetEndW: null, plannedS: 0, actualS: 0, avgW: null, verdict: null, ...o,
});
const fit = (steps: StepFit[]): WorkoutFit => ({ method: "laps", steps });

describe("targetPieces", () => {
  it("splits a ramp in proportion across its pieces", () => {
    const f = fit([step({ segment: 0, pieces: [[0, 100], [200, 300]], targetStartW: 200, targetEndW: 300, plannedS: 200, actualS: 200 })]);
    const p = targetPieces(f, [seg(0, 200, 0.8, 1.2)]);
    expect(p).toHaveLength(2);
    expect([p[0].w0, p[0].w1, p[1].w0, p[1].w1]).toEqual([200, 250, 250, 300]);
    expect([p[1].startS, p[1].endS]).toEqual([200, 300]);
  });
  it("gives no piece for a step without a target", () => {
    const f = fit([step({ pieces: [[0, 60]], actualS: 60 })]);
    expect(targetPieces(f, [seg(0, 60, null)])).toEqual([]);
  });
});

describe("stepRows", () => {
  it("has null target and verdict without a target", () => {
    const r = stepRows(fit([step({ plannedS: 60 })]), [seg(0, 60, null)]);
    expect(r[0].targetW).toBeNull();
    expect(r[0].verdict).toBeNull();
  });
  it("an unridden step reads 0 s and no average", () => {
    const r = stepRows(fit([step({ targetStartW: 150, targetEndW: 150, plannedS: 300 })]), [seg(0, 300, 0.6)]);
    expect(r[0].actualS).toBe(0);
    expect(r[0].avgW).toBeNull();
    expect(r[0].targetW).toBe(150);
  });
});

describe("plannedNote", () => {
  const w = {} as never;
  it("shows only for a session ride once loading ended without a result", () => {
    expect(plannedNote("s1", false, null, true)).toBe(false);
    expect(plannedNote("s1", true, null, true)).toBe(true);
    expect(plannedNote("s1", true, w, true)).toBe(false);
    expect(plannedNote(null, true, null, true)).toBe(false);
    expect(plannedNote(undefined, true, null, true)).toBe(false);
  });
  it("stays hidden for an activity without samples (no FIT on this device)", () => {
    expect(plannedNote("s1", true, null, false)).toBe(false);
  });
});

describe("fitSummary", () => {
  const s = (verdict: StepFit["verdict"], o: Partial<StepFit> = {}) => step({ targetStartW: 200, actualS: 60, verdict, ...o });
  it("says when every step was on target", () => {
    expect(fitSummary(fit([s("hit"), s("hit"), step({ actualS: 60 })]))).toBe("All 2 steps on target");
    expect(fitSummary(fit([s("hit")]))).toBe("On target");
  });
  it("counts the others, steps never ridden included", () => {
    expect(fitSummary(fit([s("hit"), s("under"), s("over"), s(null, { actualS: 0 })]))).toBe("1 of 4 steps on target, 1 under, 1 over, 1 not ridden");
  });
  it("is null without a target", () => {
    expect(fitSummary(fit([step({ actualS: 60 })]))).toBeNull();
  });
});
