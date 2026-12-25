import { describe, expect, it } from "vitest";
import type { GoalPace, GoalProgress, Goals } from "./analytics";
import { goalGroups, goalView, goalsSummary, periodTitle, targetShown, targetsOf, withTarget } from "./goals";

const goal = (p: Partial<GoalProgress>): GoalProgress => ({ period: "year", kind: "distance", target: 8000, done: 4000, pct: 50, pace: null, ...p });
const pace = (p: Partial<GoalPace>): GoalPace => ({ expected: 4300, status: "behind", daysLeft: 100, perWeek: 280, ...p });
const plain = (s?: string) => s?.replace(/\u00a0/g, " ");

describe("a goal on Today", () => {
  it("is in the rider's unit, with a capped bar", () => {
    const d = goalView(goal({ target: 160.9344, done: 80.4672 }), "mi");
    expect(d).toMatchObject({ label: "Distance", done: "50", target: "100 mi", pct: 50, reached: false, pace: null });
    expect(goalView(goal({ kind: "time", target: 6, done: 6.5, pct: 108 }), "km")).toMatchObject({ done: "6 h 30", target: "6 h", pct: 100, reached: true });
    expect(goalView(goal({ kind: "tss", target: 400, done: 123.4, pct: 30.85 }), "km")).toMatchObject({ done: "123", target: "400 TSS" });
    expect(plain(goalView(goal({ kind: "ascent", target: 1000, done: 500 }), "mi").target)).toBe("3 281 ft");
  });
  it("says its pace in words", () => {
    const text = (g: Partial<GoalProgress>) => plain(goalView(goal(g), "km").pace?.text);
    expect(text({ pace: pace({}) })).toBe("300 km behind. 280 km a week gets you there");
    expect(text({ pace: pace({ perWeek: null, daysLeft: 3 }), done: 7900 })).toMatch(/behind\. 100 km to go, 3 days left$/);
    expect(text({ pace: pace({ perWeek: null, daysLeft: 1 }), done: 7900 })).toMatch(/last day$/);
    expect(text({ pace: pace({ status: "onPace" }) })).toBe("On pace");
    expect(text({ pace: pace({ status: "ahead", expected: 3800 }) })).toBe("200 km ahead");
    expect(text({ pace: pace({ status: "ahead" }), done: 8100, pct: 101 })).toBe("Reached");
    expect(goalView(goal({ pace: pace({}) }), "km").pace?.at).toBeCloseTo(53.75);
  });
  it("is grouped by period", () => {
    const g = goalGroups([goal({ period: "week" }), goal({}), goal({ kind: "time" })], "2026-12-25", "km");
    expect(g.map((x) => [x.title, x.goals.length])).toEqual([["Last 7 days", 1], ["2026", 2]]);
    expect(periodTitle("month", "2026-02-01")).toBe("February");
  });
});

describe("targets in the settings", () => {
  // as an older version stored it
  const old = { updatedAt: 1, weeklyDistanceKm: 250, weeklyHours: 10, weeklyTss: null } as Goals;
  it("reads each period, also from an older record", () => {
    expect(targetsOf(old, "week")).toEqual({ distanceKm: 250, hours: 10, ascentM: null, tss: null });
    expect(targetsOf(old, "year")).toEqual({ distanceKm: null, hours: null, ascentM: null, tss: null });
    expect(targetsOf(null, "month").hours).toBeNull();
  });
  it("changes one target and keeps the others", () => {
    const g = withTarget(old, "year", "distance", 5000, "mi");
    expect(g).toMatchObject({ weeklyDistanceKm: 250, weeklyHours: 10, yearly: { distanceKm: 8046.7, hours: null } });
    expect(targetShown(g.yearly, "distance", "mi")).toBe(5000);
    expect(withTarget({ ...old, ...g }, "year", "distance", 0, "km").yearly.distanceKm).toBeNull();
    expect(withTarget(old, "week", "time", null, "km").weeklyHours).toBeNull();
  });
  it("sums them up", () => {
    expect(plain(goalsSummary({ ...old, ...withTarget(old, "year", "ascent", 90000, "km") }, "km"))).toBe("250 km, 10 h a week, 90 000 m a year");
    expect(goalsSummary(null, "km")).toBe("");
  });
});
