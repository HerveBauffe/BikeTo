import { describe, expect, it } from "vitest";
import type { ChartSegment } from "./ride";
import { blockDuration, mainSetLine, segmentAt, segmentTip, targetStats } from "./segmentInfo";

const seg = (p: Partial<ChartSegment>): ChartSegment => ({
  startS: 0, durationS: 600, kind: "steady", powerStart: 0.7, powerEnd: 0.7, cadence: null, rep: null, ...p,
});

describe("segmentInfo", () => {
  it("durations", () => {
    expect(blockDuration(45)).toBe("45 s");
    expect(blockDuration(900)).toBe("15 min");
    expect(blockDuration(90)).toBe("1 min 30");
    expect(blockDuration(5400)).toBe("1 h 30");
  });

  it("tips name the zone, the time and the watts", () => {
    expect(segmentTip(seg({ durationS: 900, powerStart: 0.83, powerEnd: 0.83 }), 200)).toEqual({ power: "166 W", detail: "Tempo, 83 %, 15 min" });
    expect(segmentTip(seg({ kind: "warmup", powerStart: 0.45, powerEnd: 0.65 }), 200).power).toBe("90 → 130 W");
    expect(segmentTip(seg({ kind: "warmup", powerStart: 0.45, powerEnd: 0.65 }), 200).detail).toBe("Warm-up, 55 %, 10 min");
    expect(segmentTip(seg({ kind: "intervalOn", durationS: 480, powerStart: 1, powerEnd: 1, rep: { index: 2, count: 4 }, cadence: 95 }), 250).detail)
      .toBe("Threshold, 100 %, 8 min, 2 of 4, 95 rpm");
    expect(segmentTip(seg({ kind: "intervalOff", powerStart: 0.5, powerEnd: 0.5 }), 200).detail).toBe("Recovery, 50 %, 10 min");
    expect(segmentTip(seg({ kind: "freeRide", powerStart: null, powerEnd: null }), 200)).toEqual({ power: "Free ride", detail: "10 min" });
    expect(segmentTip(seg({ kind: "maxEffort", durationS: 20, powerStart: null, powerEnd: null }), 200)).toEqual({ power: "All-out", detail: "20 s" });
  });

  it("main-set line in watts", () => {
    expect(mainSetLine("2 × 10 min @ 71 %", [0.71, 0.71], 360)).toBe("2 × 10 min @ 71 %, 256 W");
    expect(mainSetLine("Ramp 55 → 75 %, 10 min", [0.75, 0.55], 200)).toBe("Ramp 55 → 75 %, 10 min, 110–150 W");
    expect(mainSetLine("Ramp test", null, 200)).toBe("Ramp test");
    expect(mainSetLine("", [0.7, 0.7], 200)).toBe("");
  });

  it("average and peak targets", () => {
    const s = [seg({ durationS: 600, powerStart: 0.5, powerEnd: 0.5 }), seg({ startS: 600, durationS: 600, powerStart: 0.9, powerEnd: 0.9 }),
      seg({ startS: 1200, kind: "freeRide", powerStart: null, powerEnd: null })];
    expect(targetStats(s, 200)).toEqual({ avgW: 140, peakW: 180 });
    expect(targetStats([seg({ kind: "freeRide", powerStart: null, powerEnd: null })], 200)).toBeNull();
    expect(segmentAt(s, 0)).toBe(0);
    expect(segmentAt(s, 600)).toBe(1);
    expect(segmentAt(s, 99999)).toBe(-1);
  });
});
