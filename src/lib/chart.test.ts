import { describe, expect, it } from "vitest";
import {
  FREE_RIDE_COLOR, ZONES, isOpenEnded, powerMax, powerToY, profileShapes, profileView, segmentShapes, timeToX, timeWindow, tracePoints, wattRange, zoneColor, zoneIndex,
} from "./chart";
import type { ChartSegment } from "./ride";

const seg = (startS: number, durationS: number, p0: number | null, p1 = p0, kind: ChartSegment["kind"] = "steady"): ChartSegment =>
  ({ startS, durationS, kind, powerStart: p0, powerEnd: p1, cadence: null, rep: null });

const box = { width: 1000, height: 200 };
const view = { t0: 0, t1: 1000, pMax: 2 };

describe("zones", () => {
  it("bins powers by FTP fraction", () => {
    expect(zoneIndex(0.5)).toBe(0);
    expect(zoneIndex(0.55)).toBe(0); // upper bounds inclusive (D-29)
    expect(zoneIndex(0.56)).toBe(1);
    expect(zoneIndex(0.75)).toBe(1);
    expect(zoneIndex(0.76)).toBe(2);
    expect(zoneIndex(0.9)).toBe(2);
    expect(zoneIndex(1.0)).toBe(3);
    expect(zoneIndex(1.1)).toBe(4);
    expect(zoneIndex(1.2)).toBe(4);
    expect(zoneIndex(1.21)).toBe(5);
    expect(zoneIndex(3)).toBe(5);
    expect(zoneColor(0.7)).toBe(ZONES[1].color);
    expect(zoneColor(null)).toBe(FREE_RIDE_COLOR);
  });
});

describe("scales", () => {
  it("maps time to x", () => {
    expect(timeToX(0, view, box)).toBe(0);
    expect(timeToX(500, view, box)).toBe(500);
    expect(timeToX(250, { ...view, t0: 200, t1: 300 }, box)).toBe(500);
    expect(timeToX(10, { ...view, t1: 0 }, box)).toBe(0);
  });

  it("maps power to y, clamped, with top padding", () => {
    expect(powerToY(0, view, box)).toBe(200);
    expect(powerToY(1, view, box)).toBe(100);
    expect(powerToY(5, view, box)).toBe(0);
    expect(powerToY(-1, view, box)).toBe(200);
    expect(powerToY(2, view, { ...box, padTop: 20 })).toBe(20);
  });

  it("chooses the power axis top", () => {
    expect(powerMax([seg(0, 60, 0.5)])).toBe(1.2);
    expect(powerMax([seg(0, 60, 1.5)])).toBeCloseTo(1.62);
    expect(powerMax([], [2])).toBeCloseTo(2.16);
  });
});

describe("segmentShapes", () => {
  it("draws ramps with sloped tops and colours by mean power", () => {
    const [s] = segmentShapes([seg(0, 500, 0.4, 0.8, "warmup")], view, box);
    expect(s.points).toBe("0.0,200.0 0.0,160.0 500.0,120.0 500.0,200.0");
    expect(s.color).toBe(zoneColor(0.6));
  });

  it("skips segments outside the view and draws free ride flat and grey", () => {
    const shapes = segmentShapes([seg(0, 100, 1), seg(100, 100, null, null, "freeRide"), seg(2000, 100, 1)], { ...view, t0: 50, t1: 250 }, box);
    expect(shapes.map((s) => s.index)).toEqual([0, 1]);
    expect(shapes[1].color).toBe(FREE_RIDE_COLOR);
  });
});

describe("trace and window", () => {
  it("scales watts by FTP and keeps the visible part", () => {
    const pts = tracePoints([{ t: 0, w: 200 }, { t: 500, w: 400 }, { t: 2000, w: 100 }], 200, view, box);
    expect(pts).toBe("0.0,100.0 500.0,0.0");
    expect(tracePoints([{ t: 0, w: 200 }], 0, view, box)).toBe("");
  });

  it("shows whole workouts and rolls a window over free rides", () => {
    expect(isOpenEnded([seg(0, 14400, null, null, "freeRide")])).toBe(true);
    expect(isOpenEnded([seg(0, 60, 1), seg(60, 60, null, null, "freeRide")])).toBe(false);
    expect(timeWindow(3600, 100, false)).toEqual([0, 3600]);
    expect(timeWindow(14400, 100, true)).toEqual([0, 600]);
    expect(timeWindow(14400, 1000, true)).toEqual([430, 1030]);
  });
});

describe("static profile", () => {
  const segs = [seg(0, 600, 0.5, 0.75, "warmup"), seg(600, 300, 1.1), seg(900, 300, null, null, "freeRide")];

  it("spans the whole workout with a shared or own power scale", () => {
    expect(profileView(segs, 1200)).toEqual({ t0: 0, t1: 1200, pMax: 1.2 * 1.0 });
    expect(profileView(segs, 1200, 1.3).pMax).toBe(1.3);
    expect(profileView([seg(0, 60, 2)], 60, 1.3).pMax).toBeCloseTo(2.16);
    // duration missing: from the segments
    expect(profileView(segs, 0).t1).toBe(1200);
  });

  it("draws one zone-coloured polygon per segment, with a small gap", () => {
    const b = { width: 120, height: 50 };
    const s = profileShapes(segs, 1200, b, 1.25);
    expect(s).toHaveLength(3);
    // With its 3 px stroke, each block fills its width less 1 px a side, and its full height.
    expect(s.map((x) => x.stroke)).toEqual([3, 3, 3]);
    expect(s[0].points.split(" ")[0]).toBe("2.5,48.5");
    expect(s[2].points.split(" ")[3]).toBe("117.5,48.5");
    expect(s[1].color).toBe(ZONES[4].color);
    expect(s[2].color).toBe(FREE_RIDE_COLOR);
    // 1.1 of 1.25 → 44 px high
    expect(s[1].points.split(" ")[1]).toBe("62.5,7.5");
    // A block 1 px wide keeps its width.
    expect(profileShapes([seg(0, 1, 1), seg(1, 119, 0.5)], 120, b)[0]).toMatchObject({ stroke: 0, points: expect.stringMatching(/^0\.0,.* 1\.0,50\.0$/) });
    expect(profileShapes(segs, 1200, { width: 0, height: 50 })).toEqual([]);
    expect(profileShapes([], 0, b)).toEqual([]);
  });
});

describe("wattRange", () => {
  it("gives whole watts that neither overlap nor leave a gap", () => {
    expect(ZONES.map((_, i) => wattRange(i, 250))).toEqual(["up to 137 W", "138–187 W", "188–225 W", "226–262 W", "263–300 W", "over 300 W"]);
    expect(wattRange(1, null)).toBeUndefined();
  });
});
