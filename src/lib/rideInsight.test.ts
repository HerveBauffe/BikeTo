import { describe, expect, it } from "vitest";
import { compareRows, effortLength, effortRows, effortsTitle, isUnder, type Effort, type Efforts, type RideSide } from "./rideInsight";

const effort = (start: number, s: number, avgW: number | null, targetW: number | null = 320, maxHr: number | null = 188): Effort =>
  ({ start, end: start + (avgW == null ? 0 : s), riddenS: avgW == null ? 0 : s, plannedS: s, avgW, targetW, maxHr });
const efforts = (list: Effort[], main = list.map((_, i) => i)): Efforts => ({ source: "plan", list, main });

describe("efforts", () => {
  it("says a length", () => {
    expect([30, 40, 60, 90, 178, 434, 1200].map(effortLength)).toEqual(["30 s", "40 s", "1 min", "1 min 30", "3 min", "7 min 15", "20 min"]);
  });
  it("lists the main set, one left out included", () => {
    const e = efforts([effort(0, 30, 330), effort(600, 180, 310), effort(960, 180, 287), effort(1320, 180, null)], [1, 2, 3]);
    expect(effortRows(e).map((r) => [r.label, r.watts, r.under])).toEqual([["1", 310, false], ["2", 287, true], ["3", null, false]]);
    expect(effortsTitle(e)).toBe("3 × 3 min");
  });
  it("groups many short ones by set", () => {
    // 3 sets of 7 × 40/20 s, five minutes apart
    const list = [0, 1, 2].flatMap((s) => Array.from({ length: 7 }, (_, i) => effort(s * 720 + i * 60, 40, 320 + s * 10, 332, 180 + s)));
    const rows = effortRows(efforts(list));
    expect(rows.map((r) => [r.label, r.watts, r.hr])).toEqual([["7 × 40 s", 320, 180], ["7 × 40 s", 330, 181], ["7 × 40 s", 340, 182]]);
  });
  it("names efforts of all lengths, and a single one", () => {
    expect(effortsTitle(efforts([effort(0, 200, 300), effort(500, 420, 280)]))).toBe("2 efforts");
    expect(effortsTitle(efforts([effort(0, 1200, 280)]))).toBe("1 effort of 20 min");
  });
  it("judges as the step table", () => {
    expect([isUnder(311, 320), isUnder(300, 320), isUnder(140, 150), isUnder(null, 320), isUnder(300, null)]).toEqual([false, true, false, false, false]);
  });
});

describe("comparison", () => {
  const side = (p: Partial<RideSide>): RideSide => ({ id: "a", startTime: 0, name: "", movingS: 5400, avgW: 200, avgHr: 150, rpe: null, reps: null, ...p });
  const reps = { count: 6, lengthS: 180, watts: 296.4, zone: 4, maxHr: 188.2 };
  it("compares the efforts, or the whole ride", () => {
    expect(compareRows({ now: side({ reps }), then: side({ reps: { ...reps, count: 4, maxHr: null } }), says: null })).toEqual([
      { label: "Efforts", then: "4 × 3 min", now: "6 × 3 min" }, { label: "Power", then: "296 W", now: "296 W" },
    ]);
    expect(compareRows({ now: side({ reps, rpe: 8 }), then: side({ rpe: 6, avgHr: null }), says: null }).map((r) => [r.label, r.then, r.now]))
      .toEqual([["Time", "1 h 30", "1 h 30"], ["Average power", "200 W", "200 W"], ["Effort", "6/10", "8/10"]]);
  });
});
