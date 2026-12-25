import { describe, expect, it } from "vitest";
import { effortDiff, effortFill, effortLength, effortRows, effortsNote, effortsTitle, isUnder, type Effort, type Efforts } from "./rideInsight";

const effort = (start: number, s: number, avgW: number | null, targetW: number | null = 320, maxHr: number | null = 188): Effort =>
  ({ start, end: start + (avgW == null ? 0 : s), riddenS: avgW == null ? 0 : s, plannedS: s, avgW, targetW, maxHr });
const efforts = (list: Effort[], main = list.map((_, i) => i)): Efforts => ({ source: "plan", list, main });

describe("efforts", () => {
  it("says a length", () => {
    expect([31, 40, 59, 61, 90, 178, 434, 1200].map(effortLength)).toEqual(["31 s", "40 s", "1 min", "1 min", "1 min 30", "3 min", "7 min 15", "20 min"]);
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
  it("labels efforts of different lengths by their length", () => {
    const e = efforts([effort(0, 60, 224, null), effort(200, 600, 189, null), effort(900, 60, 224, null), effort(1100, 600, 189, null)]);
    expect(effortRows(e).map((r) => r.label)).toEqual(["1 min", "10 min", "1 min", "10 min"]);
    expect(effortsTitle(e)).toBe("2 × 10 min and 2 × 1 min");
  });
  it("splits sets where the length changes", () => {
    const list = [effort(0, 360, 240), ...Array.from({ length: 12 }, (_, i) => effort(400 + i * 60, 30, 330))];
    expect(effortRows(efforts(list)).map((r) => r.label)).toEqual(["6 min", "12 × 30 s"]);
    expect(effortsTitle(efforts(list))).toBe("6 min and 12 × 30 s");
  });
  it("names efforts of all lengths, and a single one", () => {
    expect(effortsTitle(efforts([effort(0, 200, 300), effort(500, 420, 280)]))).toBe("2 efforts");
    expect(effortsTitle(efforts([effort(0, 1200, 280)]))).toBe("1 effort of 20 min");
  });
  it("fills the bar at the plan, and says the difference", () => {
    const rows = effortRows(efforts([effort(0, 180, 320), effort(400, 180, 288), effort(800, 180, 332), effort(1200, 180, null)]));
    expect(rows.map((r) => [effortFill(r, rows), effortDiff(r)])).toEqual([[1, "0 W"], [0.9, "−32 W"], [1, "+12 W"], [0, null]]);
    expect(effortsNote(rows)).toBe("A full bar is the planned 320 W");
    const free = effortRows(efforts([effort(0, 180, 300, null), effort(400, 180, 240, null)]));
    expect(free.map((r) => [effortFill(r, free), effortDiff(r)])).toEqual([[1, null], [0.8, null]]);
    expect(effortsNote(free)).toBe("A full bar is the strongest one");
  });
  it("judges as the step table", () => {
    expect([isUnder(311, 320), isUnder(300, 320), isUnder(140, 150), isUnder(null, 320), isUnder(300, null)]).toEqual([false, true, false, false, false]);
  });
});
