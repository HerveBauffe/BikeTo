import { describe, expect, it } from "vitest";
import { clock } from "./format";
import type { RideState } from "./ride";
import { powerGap, timeTile } from "./rideTiles";

const st = (p: Partial<RideState>) => p as RideState;

describe("timeTile", () => {
  it("shows the time ridden, not the workout position, after a skip", () => {
    const s = st({ elapsedS: 900, movingS: 300, workoutRemainingS: 2700, totalS: 320 });
    expect(timeTile(s, false, 3600)).toEqual({ label: "Elapsed", value: clock(300), sub: `${clock(2700)} left` });
  });

  it("free ride: riding time and total", () => {
    const s = st({ movingS: 300, totalS: 360 });
    expect(timeTile(s, true, 0)).toEqual({ label: "Riding", value: clock(300), sub: `total ${clock(360)}` });
  });

  it("before the start: zero and the whole workout left", () => {
    expect(timeTile(null, false, 3600)).toEqual({ label: "Elapsed", value: clock(0), sub: `${clock(3600)} left` });
  });
});

describe("powerGap", () => {
  it("is on target within 5 %, at least 10 W", () => {
    expect(powerGap(243, 245)).toMatchObject({ state: "on", text: "on target" });
    expect(powerGap(110, 100)?.state).toBe("on");
    expect(powerGap(257.4, 245)).toMatchObject({ state: "on" });
    expect(powerGap(258, 245)).toMatchObject({ state: "over", text: "13 W over" });
    expect(powerGap(89, 100)).toMatchObject({ state: "under", text: "11 W under" });
  });
  it("places the power on a ±20 % gauge, clamped", () => {
    expect(powerGap(200, 200)).toMatchObject({ pos: 50, band: 12.5 });
    expect(powerGap(220, 200)?.pos).toBeCloseTo(75);
    expect(powerGap(0, 200)?.pos).toBe(0);
    expect(powerGap(900, 200)?.pos).toBe(100);
  });
  it("needs both numbers", () => {
    expect(powerGap(null, 200)).toBeNull();
    expect(powerGap(200, null)).toBeNull();
    expect(powerGap(200, 0)).toBeNull();
  });
});
