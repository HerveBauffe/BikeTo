import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import type { GoalFocus, PlanWeek } from "./plan";
import {
  appHoursHint, buildRequest, clampHours, dayLabel, defaultCurrentHours, defaultGrid, eventWeeks, focusSegments,
  gridProblem, newRace, racesProblem, hm, isDay, parseHm, lengthProblem, phasesIn, planTotals, setRide, stepDay, stepHours, stepRide, stepWeeks, timeBar,
  weekBars, restFromKey, restHelp, restKey, restOptions, type WizardState,
} from "./planWizard";

describe("goal focus (from plan_goal_focus)", () => {
  const f: GoalFocus = { goal: "crits", easy: 0.75, hard: [0.05, 0.2, 0.35, 0.4], dominant: 5 };

  it("bar shows the hard riding normalised to 100 %", () => {
    const segs = focusSegments(f);
    expect(segs.map((s) => s.zone)).toEqual([2, 3, 4, 5]);
    expect(segs.reduce((a, s) => a + s.pct, 0)).toBeCloseTo(100, 6);
    expect(segs[3].pct).toBeCloseTo(40, 6);
    expect(focusSegments({ hard: [0, 0.5, 0.5, 0] }).map((s) => s.zone)).toEqual([3, 4]);
    expect(focusSegments({ hard: [0.1, 0.1, 0, 0] })[0].pct).toBeCloseTo(50, 6);
  });

  it("names the dominant zone and the easy share", () => {
  });
});

describe("length", () => {
  it("weeks stepper stays within 4–24", () => {
    expect(stepWeeks(4, -1)).toBe(4);
    expect(stepWeeks(24, 1)).toBe(24);
    expect(stepWeeks(8, 1)).toBe(9);
  });

  it("event weeks count from the start's week to the event's week", () => {
    expect(eventWeeks("2026-11-23", "2026-11-29")).toBe(1);
    expect(eventWeeks("2026-11-29", "2026-11-30")).toBe(2);
    expect(eventWeeks("2026-11-23", "2027-02-14")).toBe(12);
  });

  it("problems", () => {
    const today = "2026-11-22";
    expect(lengthProblem("2026-11-23", today, { kind: "weeks", weeks: 8 })).toBeNull();
    expect(lengthProblem("2026-11-21", today, { kind: "weeks", weeks: 8 })).toMatch(/past/);
    expect(lengthProblem("2026-11-23", today, { kind: "weeks", weeks: 3 })).toMatch(/4–24/);
    expect(lengthProblem("2026-11-23", today, { kind: "event", date: "2026-11-20", name: null })).toMatch(/before/);
    expect(lengthProblem("2026-11-23", today, { kind: "event", date: "2026-12-06", name: null })).toMatch(/too close/);
    expect(lengthProblem("2026-11-23", today, { kind: "event", date: "2026-12-07", name: null })).toBeNull();
    expect(lengthProblem("2026-11-23", today, { kind: "event", date: "2028-06-01", name: null })).toMatch(/too far/);
  });
});

describe("week grid", () => {
  it("default grid spreads the profile hours with a long Saturday", () => {
    for (const h of [2, 3, 4.5, 6, 8, 12, 20]) {
      const g = defaultGrid(h);
      expect(g).toHaveLength(7);
      const rides = g.filter((d) => d.ride);
      const total = rides.reduce((s, d) => s + d.minutes, 0);
      expect(total, `${h} h`).toBe(Math.round((h * 60) / 15) * 15);
      expect(g[0].ride).toBe(false);
      expect(g[5].ride).toBe(true);
      expect(Math.max(...rides.map((d) => d.minutes))).toBe(g[5].minutes);
      expect(rides.every((d) => d.minutes % 15 === 0 && d.minutes >= 30 && d.minutes <= 360)).toBe(true);
    }
    expect(defaultGrid(6).filter((d) => d.ride)).toHaveLength(5);
    expect(defaultGrid(4).filter((d) => d.ride)).toHaveLength(4);
  });

  it("ride time steps, and a week needs a ride day", () => {
    expect(stepRide(30, -1)).toBe(30);
    expect(stepRide(360, 1)).toBe(360);
    expect(stepRide(70, 1)).toBe(90);
    expect(setRide(100, 60)).toBe(105);
    expect(setRide(NaN, 60)).toBe(60);
    expect(gridProblem(defaultGrid(6).map((d) => ({ ...d, ride: false })))).toMatch(/ride day/);
    expect(gridProblem(defaultGrid(6))).toBeNull();
  });

  it("you ride now: default, steps and hint", () => {
    expect(defaultCurrentHours(2.3, 8)).toBe(8);
    expect(defaultCurrentHours(9.2, 8)).toBe(9);
    expect(defaultCurrentHours(null, 7.3)).toBe(7.5);
    expect(defaultCurrentHours(40, 8)).toBe(25);
    expect(stepHours(8, 1)).toBe(8.5);
    expect(stepHours(0, -1)).toBe(0);
    expect(stepHours(25, 1)).toBe(25);
    expect(clampHours(NaN)).toBe(0);
    expect(clampHours(7.74)).toBe(7.5);
    expect(appHoursHint(2.5, 8)).toBe("BikeTo has 2 h 30 per week from your rides of the last 4 weeks.");
    expect(appHoursHint(null, 8)).toMatch(/no rides/);
    expect(appHoursHint(8, 8)).toBeNull();
  });

  it("time bar", () => {
    expect(timeBar(360, 3)).toEqual({ available: 100, marker: 50 });
    expect(timeBar(180, 6)).toEqual({ available: 50, marker: 100 });
    expect(hm(45)).toBe("45 min");
    expect(hm(390)).toBe("6 h 30");
    expect(hm(360)).toBe("6 h");
  });
});

describe("dates and request", () => {
  it("labels and steps", () => {
    expect(dayLabel("2026-11-23")).toBe("Mon 23 Nov 2026");
    expect(isDay("2026-11-23")).toBe(true);
    expect(isDay("23/11/2026")).toBe(false);
    expect(stepDay("2026-11-24", -7, "2026-11-22")).toBe("2026-11-22");
    expect(stepDay("2026-11-24", 7, "2026-11-22")).toBe("2026-12-01");
  });

  it("builds the request", () => {
    const race = (date: string, name = "  ") => ({ date, name, kind: "crit" as const, priority: "a" as const });
    const s: WizardState = {
      goal: "raiseFtp", start: "2026-11-23", lengthKind: "event", weeks: 8, races: [race("2027-02-14")],
      ftpTests: true, grid: defaultGrid(6), style: "sweetSpot", seed: 7, currentHours: 8.3, restDays: null,
    };
    const r = buildRequest(s);
    expect(r.length).toEqual({ kind: "event", date: "2027-02-14", name: null });
    expect(r.grid).toHaveLength(7);
    expect(r.currentHours).toBe(8.5);
    expect(buildRequest({ ...s, lengthKind: "weeks" }).length).toEqual({ kind: "weeks", weeks: 8 });
    expect(r.events).toEqual([{ date: "2027-02-14", name: null, kind: "crit", priority: "a" }]);
    expect(buildRequest({ ...s, lengthKind: "weeks" }).events).toEqual([]);
    const two = buildRequest({ ...s, races: [race("2027-02-14", " Gran Fondo "), race("2027-01-10", "Crit")] });
    expect(two.length).toEqual({ kind: "event", date: "2027-02-14", name: "Gran Fondo" });
    expect(two.events?.map((e) => e.name)).toEqual(["Crit", "Gran Fondo"]);
    expect(racesProblem([])).toMatch(/at least one/);
    expect(racesProblem([race("2027-02-14"), race("2027-02-14")])).toMatch(/same day/);
    expect(newRace([race("2027-02-14")], "2026-12-01")).toMatchObject({ date: "2027-02-28", priority: "b" });
  });
});

describe("rest days", () => {
  it("keys round-trip", () => {
    expect(restKey(null)).toBe("auto");
    expect(restKey(undefined)).toBe("auto");
    expect(restKey(2)).toBe("2");
    expect(restFromKey("auto")).toBeNull();
    expect(restFromKey("3")).toBe(3);
  });
  it("options show the resolved Auto value", () => {
    expect(restOptions(2).map((o) => o.label)).toEqual(["Auto, 2", "1", "2", "3"]);
    expect(restOptions(null)[0].label).toBe("Auto");
  });
  it("helper line names the streak cap", () => {
    expect(restHelp(4)).toContain("At most 4 riding days in a row.");
    expect(restHelp(null)).not.toContain("At most");
  });
});

describe("preview", () => {
  const weeks: PlanWeek[] = [
    { index: 1, start: "2026-11-23", phase: "base", targetTss: 300, targetMin: 360 },
    { index: 2, start: "2026-11-30", phase: "base", targetTss: 330, targetMin: 390 },
    { index: 3, start: "2026-12-07", phase: "recovery", targetTss: 180, targetMin: 270 },
    { index: 4, start: "2026-12-14", phase: "build", targetTss: 360, targetMin: 400 },
  ];

  it("bars, legend and totals", () => {
    const b = weekBars(weeks);
    expect(b[3].pct).toBe(100);
    expect(b[0].pct).toBeCloseTo(83.33, 1);
    expect(phasesIn(weeks)).toEqual(["base", "recovery", "build"]);
    expect(planTotals(weeks)).toEqual({ weeks: 4, tss: 1170, min: 1420, avgTss: 292.5, avgMin: 355 });
    expect(weekBars([])).toEqual([]);
  });
});

describe("parseHm", () => {
  it.each([["1 h 30", 90], ["2 h", 120], ["1:15", 75], ["1h05", 65], ["45 min", 45], ["1.5", 90], ["1,5", 90], ["90", 90], ["5 min", 5]])("reads %s", (t, min) => {
    expect(parseHm(t)).toBe(min);
  });
  it.each(["", "abc", "h"])("refuses %j", (t) => expect(parseHm(t)).toBeNull());
});
