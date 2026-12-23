import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { ZONES, SWEET_SPOT_COLOR } from "./chart";
import {
  daysBetween, gridOn, isTouched, planEvents, gridTotals, planLastDay, regridTotals, movedFrom, sessionCategory, sessionColor, sessionsOn, viewWeeks,
  unmatchedActivities, unmatchedRides, weekDays, weekStartOf, weekdayOf, type ActivityBrief, type DaySlot, type Plan, type PlannedSession,
  type SessionState,
} from "./plan";

describe("days and weeks", () => {
  it("weekday with Monday = 0", () => {
    expect(weekdayOf("2026-11-23")).toBe(0); // Monday
    expect(weekdayOf("2026-11-22")).toBe(6); // Sunday
    expect(weekdayOf("2028-02-29")).toBe(1); // Tuesday
  });

  it("week start and days", () => {
    expect(weekStartOf("2026-11-22")).toBe("2026-11-16");
    expect(weekStartOf("2026-11-23")).toBe("2026-11-23");
    expect(weekStartOf("2027-01-01")).toBe("2026-12-28");
    const w = weekDays("2026-11-26");
    expect(w).toHaveLength(7);
    expect([w[0], w[6]]).toEqual(["2026-11-23", "2026-11-29"]);
  });

  it("the month view shows last week, this one and the next two", () => {
    for (const day of ["2026-12-21", "2026-12-23", "2026-12-27"]) {
      const rows = viewWeeks(day);
      expect(rows.map((r) => r[0])).toEqual(["2026-12-14", "2026-12-21", "2026-12-28", "2027-01-04"]);
      expect(rows[3][6]).toBe("2027-01-10");
    }
  });

  it("counts days", () => {
    expect(daysBetween("2026-11-22", "2026-12-01")).toBe(9);
    expect(daysBetween("2026-12-01", "2026-11-22")).toBe(-9);
  });

  it("moved from", () => {
    expect(movedFrom({ date: "2026-11-26", plannedDate: "2026-11-24" })).toBe("Tue");
    expect(movedFrom({ date: "2026-11-24", plannedDate: "2026-11-24" })).toBeNull();
  });
});

describe("session colours", () => {
  it("maps kinds to library categories", () => {
    expect(sessionCategory({ type: "workout", workoutKind: "sweet_spot" })).toBe("sweetSpot");
    expect(sessionCategory({ type: "workout", workoutKind: "openers" })).toBe("endurance");
    expect(sessionCategory({ type: "ftpTest" })).toBe("ftpTest");
    expect(sessionCategory({ type: "library", workoutId: "x" }, "threshold")).toBe("threshold");
    expect(sessionCategory({ type: "library", workoutId: "x" })).toBe("endurance");
  });

  it("uses the zone palette", () => {
    expect(sessionColor({ type: "workout", workoutKind: "recovery" })).toBe(ZONES[0].color);
    expect(sessionColor({ type: "workout", workoutKind: "vo2max" })).toBe(ZONES[4].color);
    expect(sessionColor({ type: "workout", workoutKind: "sweet_spot" })).toBe(SWEET_SPOT_COLOR);
    expect(sessionColor({ type: "event" })).toBe(ZONES[4].color);
  });
});

describe("week grid", () => {
  it("totals ride days with time", () => {
    const off = { ride: false, minutes: 60 };
    const on = (minutes: number) => ({ ride: true, minutes });
    expect(gridTotals([off, on(60), on(0), on(90), off, off, on(400)])).toEqual({ rides: 3, minutes: 510 });
  });
});

describe("calendar helpers", () => {
  const s = (id: string, date: string) => ({ id, date }) as PlannedSession;
  const st = (id: string, activityId: string | null) => ({ id, status: "done", activityId, doneTss: null }) as SessionState;
  const a = (id: string, day: string) => ({ id, day }) as ActivityBrief;

  it("sessions of a day with their state; unmatched activities", () => {
    const cal = {
      sessions: [s("A", "2026-11-23"), s("B", "2026-11-24")],
      states: [st("A", "R1"), st("B", null)],
      activities: [a("R1", "2026-11-23"), a("R2", "2026-11-23"), a("R3", "2026-11-24")],
    };
    const on = sessionsOn(cal, "2026-11-23");
    expect(on.map((x) => [x.session.id, x.state?.activityId])).toEqual([["A", "R1"]]);
    expect(unmatchedActivities(cal, "2026-11-23").map((x) => x.id)).toEqual(["R2"]);
    expect(unmatchedActivities(cal, "2026-11-24").map((x) => x.id)).toEqual(["R3"]);
  });

  it("unmatched rides: cycling and strength (Count this ride)", () => {
    const b = (id: string, sport: ActivityBrief["sport"]) => ({ id, day: "2026-11-23", sport }) as ActivityBrief;
    const cal = {
      states: [st("A", "R1")],
      activities: [b("R1", "cycling"), b("R2", "gravelCycling"), b("RUN", "running"), b("R3", "indoorCycling"), b("W", "walking"), b("G", "strength")],
    };
    expect(unmatchedRides(cal, "2026-11-23").map((x) => x.id)).toEqual(["R2", "R3", "G"]);
    expect(unmatchedActivities(cal, "2026-11-23").map((x) => x.id)).toEqual(["R2", "RUN", "R3", "W", "G"]);
  });
});

describe("week grid edit", () => {
  const g = (min: number): DaySlot[] => Array.from({ length: 7 }, () => ({ ride: min > 0, minutes: min }));
  const plan = (length: Plan["request"]["length"]) =>
    ({
      request: { start: "2026-11-25", length, grid: g(30) },
      weeks: [{ index: 1, start: "2026-11-23" }, { index: 2, start: "2026-11-30" }],
      gridChanges: [{ from: "2026-11-23", grid: g(60) }, { from: "2026-12-02", grid: g(30) }],
    }) as unknown as Plan;

  it("last day: the event, else the last Sunday", () => {
    expect(planLastDay(plan({ kind: "weeks", weeks: 2 }))).toBe("2026-12-06");
    expect(planLastDay(plan({ kind: "event", date: "2026-12-05", name: null }))).toBe("2026-12-05");
  });

  it("grid in force on a day", () => {
    const p = plan({ kind: "weeks", weeks: 2 });
    expect(gridOn(p, "2026-12-01")[0].minutes).toBe(60);
    expect(gridOn(p, "2026-12-02")[0].minutes).toBe(30);
    expect(gridOn({ ...p, gridChanges: undefined }, "2026-12-01")[0].minutes).toBe(30);
  });

  it("totals", () => {
    const w = { index: 1, start: "2026-11-23", phase: "base" as const };
    expect(regridTotals([
      { ...w, beforeTss: 300, afterTss: 250, beforeMin: 300, afterMin: 240 },
      { ...w, beforeTss: 200, afterTss: 210, beforeMin: 200, afterMin: 220 },
    ])).toEqual({ beforeTss: 500, afterTss: 460, beforeMin: 500, afterMin: 460 });
  });
});

describe("the rider's changes and races", () => {
  it("a session the rider changed", () => {
    const s = { planId: "P", pinned: false, skipped: false, date: "2026-11-24", plannedDate: "2026-11-24" };
    expect(isTouched(s)).toBe(false);
    expect(isTouched({ ...s, pinned: true })).toBe(true);
    expect(isTouched({ ...s, skipped: true })).toBe(true);
    expect(isTouched({ ...s, date: "2026-11-25" })).toBe(true);
    expect(isTouched({ ...s, planId: null, pinned: true })).toBe(false);
  });

  it("races by date; an older event plan has one", () => {
    expect(planEvents({ length: { kind: "weeks", weeks: 8 } })).toEqual([]);
    expect(planEvents({ length: { kind: "event", date: "2027-03-20", name: "24h" } }))
      .toEqual([{ date: "2027-03-20", name: "24h", kind: "roadRace", priority: "a" }]);
    const e = (date: string) => ({ date, name: null, kind: "crit" as const, priority: "b" as const });
    expect(planEvents({ length: { kind: "event", date: "2027-03-20", name: null }, events: [e("2027-03-20"), e("2027-02-01")] }).map((x) => x.date))
      .toEqual(["2027-02-01", "2027-03-20"]);
  });
});
