import { describe, expect, it } from "vitest";
import { FREE_RIDE_COLOR, ZONES, zoneColor } from "./chart";
import type { ChartSegment, Step, StepTarget } from "./ride";
import { groupRows, groupSteps, stepColor, stepDuration, stepTarget, stepWatts, workoutParts } from "./steps";

const step = (durationS: number, target: StepTarget, rep: Step["rep"] = null, startS = 0): Step =>
  ({ startS, durationS, target, cadence: null, rep });

describe("stepDuration", () => {
  it("formats seconds, minutes and hours", () => {
    expect(stepDuration(45)).toBe("45 s");
    expect(stepDuration(0)).toBe("0 s");
    expect(stepDuration(60)).toBe("1 min");
    expect(stepDuration(180)).toBe("3 min");
    expect(stepDuration(90)).toBe("1 min 30 s");
    expect(stepDuration(3599)).toBe("59 min 59 s");
    expect(stepDuration(3600)).toBe("1 h 00");
    expect(stepDuration(3900)).toBe("1 h 05");
    expect(stepDuration(3929)).toBe("1 h 05");
  });
});

describe("steps", () => {
  it("uses FTP × intensity, rounded to 1 W", () => {
    expect(stepWatts(1.1, 249, 100)).toBe(274);
    expect(stepWatts(1.0, 250, 105)).toBe(263);
  });
});

describe("stepColor", () => {
  it("matches the chart's zone colours", () => {
    expect(stepColor(step(60, { kind: "steady", power: 1.1 }))).toBe(zoneColor(1.1));
    expect(stepColor(step(60, { kind: "ramp", from: 0.5, to: 0.9 }))).toBe(zoneColor(0.7));
    expect(stepColor(step(60, { kind: "freeRide" }))).toBe(FREE_RIDE_COLOR);
    expect(stepColor(step(60, { kind: "maxEffort" }))).toBe(ZONES[5].color);
  });
});

describe("stepTarget", () => {
  it("is the target part of the step text", () => {
    expect(stepTarget(step(180, { kind: "steady", power: 1.1 }), 249, 100)).toBe("274 W");
    expect(stepTarget(step(300, { kind: "ramp", from: 0.6, to: 0.88 }), 250, 100)).toBe("To 220 W");
    expect(stepTarget(step(300, { kind: "ramp", from: 0.6, to: 0.601 }), 250, 100)).toBe("150 W");
    expect(stepTarget(step(300, { kind: "freeRide" }), 250, 100)).toBe("free ride");
    expect(stepTarget(step(30, { kind: "maxEffort" }), 250, 100)).toBe("all-out");
  });
});

/** One step per letter: same letter, same step. */
const letters = (t: string) => [...t].map((c, i) => step(60 * (c.charCodeAt(0) - 64), { kind: "steady", power: 0.5 }, null, i));
const spans = (t: string) => groupSteps(letters(t)).map((g) => t.slice(g.start, g.start + g.length) + "/" + g.period);

describe("groupSteps", () => {
  it("folds repeated steps, a last recovery left out included", () => {
    expect(spans("WABABABAEC")).toEqual(["W/1", "ABABABA/2", "E/1", "C/1"]);
    expect(spans("WABCABCX")).toEqual(["W/1", "ABCABC/3", "X/1"]);
    expect(spans("WAAAC")).toEqual(["W/1", "AAA/1", "C/1"]);
  });
  it("keeps sets with a rest between them apart", () => {
    expect(spans("ABABRABAB")).toEqual(["ABAB/2", "R/1", "ABAB/2"]);
  });
  it("leaves the rest alone", () => {
    expect(spans("ABC")).toEqual(["A/1", "B/1", "C/1"]);
    expect(spans("ABAC")).toEqual(["A/1", "B/1", "A/1", "C/1"]);
    expect(groupSteps([])).toEqual([]);
  });
});

describe("groupRows", () => {
  const steps = letters("WABABABAC"); // 4 × A, 3 × B from index 1
  const rows = (current: number | null) =>
    groupRows(steps, groupSteps(steps)[1], current).map((r) => `${r.state} ${r.rep?.index}/${r.rep?.count} @${r.index}`);

  it("shows the first round before the block", () => {
    expect(rows(null)).toEqual(["next 1/4 @1", "next 1/3 @2"]);
    expect(rows(0)).toEqual(["next 1/4 @1", "next 1/3 @2"]);
  });
  it("moves each row on in place", () => {
    expect(rows(1)).toEqual(["now 1/4 @1", "next 1/3 @2"]);
    expect(rows(2)).toEqual(["next 2/4 @3", "now 1/3 @2"]);
    expect(rows(3)).toEqual(["now 2/4 @3", "next 2/3 @4"]);
    expect(rows(6)).toEqual(["next 4/4 @7", "now 3/3 @6"]);
    expect(rows(7)).toEqual(["now 4/4 @7", "past 3/3 @6"]);
    expect(rows(8)).toEqual(["past 4/4 @7", "past 3/3 @6"]);
  });
  it("gives a step on its own no count", () => {
    expect(groupRows(steps, groupSteps(steps)[0], 0)).toEqual([{ index: 0, step: steps[0], state: "now", rep: null }]);
  });
  it("counts a repeated single step", () => {
    const same = letters("AAA");
    expect(groupRows(same, groupSteps(same)[0], 1)).toMatchObject([{ index: 1, state: "now", rep: { index: 2, count: 3 } }]);
  });
});

describe("workoutParts", () => {
  const seg = (kind: ChartSegment["kind"], durationS: number, a: number | null, b = a, cadence: number | null = null): ChartSegment =>
    ({ startS: 0, durationS, kind, powerStart: a, powerEnd: b, cadence, rep: null });
  it("names each part once with its count", () => {
    const on = seg("intervalOn", 480, 0.98);
    const off = seg("intervalOff", 240, 0.55);
    const parts = workoutParts([seg("warmup", 900, 0.45, 0.72), on, off, on, off, on, seg("steady", 1200, 0.7, 0.7, 95), seg("maxEffort", 30, null)], 250);
    expect(parts.map((p) => `${p.name} | ${p.durationS} | ${p.power}`)).toEqual([
      "Warm-up | 900 | 113 to 180 W", "Threshold, 3 times | 480 | 245 W", "Recovery, 2 times | 240 | 138 W", "Endurance, 95 rpm | 1200 | 175 W", "All-out | 30 | ",
    ]);
  });
});
