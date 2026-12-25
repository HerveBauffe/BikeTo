import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import {
  loadBar, ACTIVITY_COLOR, canRide, canTarget, dayChips, dropTarget, durationText, isTargetOnly, kindText,
  compactHours, viewTotals, weekRowLabel, pressDecision, rangeTitle, weekTotals, LONG_PRESS_MS,
} from "./calendarView";
import { SWEET_SPOT_COLOR, ZONES } from "./chart";
import { viewWeeks, weekDays, type ActivityBrief, type PlanWeek, type PlannedSession, type SessionState } from "./plan";

const session = (p: Partial<PlannedSession>): PlannedSession => ({
  id: "S", updatedAt: 1, deleted: false, planId: "P", date: "2026-11-24", plannedDate: "2026-11-24", role: "key",
  kind: { type: "workout", workoutKind: "sweet_spot" }, title: "Sweet spot 3×12", durationMin: 60, targetTss: 70,
  intensity: 3, workout: null, formatId: null, skipped: false, activityId: null, easedFrom: null, pinned: false, autoNote: null, forEvent: null, ...p,
});
const state = (id: string, status: SessionState["status"], activityId: string | null = null, doneTss: number | null = null): SessionState =>
  ({ id, status, activityId, doneTss, canEase: status !== "done" });
const act = (p: Partial<ActivityBrief>): ActivityBrief => ({
  id: "R", startTime: 0, day: "2026-11-24", name: "Morning ride", sport: "cycling", load: 50, movingS: 3600, sessionId: null, ...p,
});

it("titles the weeks shown", () => {
  expect(rangeTitle("2026-12-14", "2027-01-10", "2026-12-23")).toBe("14 Dec – 10 Jan");
  expect(rangeTitle("2026-06-01", "2026-06-28", "2026-12-23")).toBe("1 – 28 Jun");
  expect(rangeTitle("2025-06-02", "2025-06-29", "2026-12-23")).toBe("2 – 29 Jun 2025");
});

describe("week row labels", () => {
  it("compare each row's Monday with this week, not with the anchor", () => {
    // today is Wed 2026-12-09 (week of 2026-12-07); the anchor is paged one week forward
    const rows = ["2026-12-07", "2026-12-14", "2026-12-21"]; // rows of anchor 2026-12-16: prev, anchor, next weeks
    expect(rows.map((r) => weekRowLabel(r, "2026-12-09"))).toEqual(["This week", "Next week", "Week of 21 Dec"]);
    expect(weekRowLabel("2026-11-30", "2026-12-09")).toBe("Last week");
  });
});

const legs = (p: Partial<PlannedSession> = {}) =>
  session({ id: "L", role: "strength", kind: { type: "strength", session: "legs", exercises: [] }, title: "Legs", durationMin: 40, targetTss: 0, ...p });

describe("strength (D-63)", () => {
  it("comes after the ride of the day, without TSS until done", () => {
    const cal = { sessions: [legs(), session({ id: "A" })], states: [state("L", "planned"), state("A", "planned")], activities: [act({ id: "X" })] };
    const chips = dayChips(cal, "2026-11-24");
    expect(chips.map((c) => c.id)).toEqual(["A", "L", "X"]);
    expect([chips[1].tss, chips[1].color, chips[1].durationMin]).toEqual([null, "var(--muted)", 40]);
    expect(chips[1].type === "session" && chips[1].movable).toBe(true);
    const done = dayChips({ ...cal, states: [state("L", "done", "G", 7.4)] }, "2026-11-24");
    expect(done.find((c) => c.id === "L")?.tss).toBe(7);
    // Done without a heart rate: no load to show.
    expect(dayChips({ ...cal, states: [state("L", "done", "G", null)] }, "2026-11-24").find((c) => c.id === "L")?.tss).toBeNull();
  });
  it("is not in the planned totals", () => {
    const days = Array.from({ length: 7 }, (_, i) => `2026-11-${23 + i}`);
    const cal = { sessions: [session({ id: "A" })], states: [state("A", "planned")], activities: [act({})], weeks: [] };
    const more = { ...cal, sessions: [...cal.sessions, legs()], states: [...cal.states, state("L", "planned")] };
    for (const today of ["2026-11-24", "2026-12-20"]) expect(weekTotals(more, days, today)).toEqual(weekTotals(cal, days, today));
    expect(viewTotals(more, days)).toEqual(viewTotals(cal, days));
  });
  it("has nothing to ride", () => {
    expect(canRide(legs())).toBe(false);
    expect(isTargetOnly(legs())).toBe(false);
    expect(kindText(legs().kind)).toBe("Strength");
  });
});

describe("chips", () => {
  it("sessions with state, colour and hints, then unmatched activities", () => {
    const cal = {
      sessions: [
        session({ id: "A", date: "2026-11-24", plannedDate: "2026-11-23" }),
        session({ id: "B", kind: { type: "library", workoutId: "W" }, easedFrom: {} as PlannedSession["easedFrom"] }),
      ],
      states: [state("A", "done", "R1", 64.6), state("B", "skipped")],
      activities: [act({ id: "R1" }), act({ id: "R2", name: "", load: null, movingS: 1830 })],
    };
    const chips = dayChips(cal, "2026-11-24", (id) => (id === "W" ? "vo2max" : null));
    expect(chips.map((c) => c.type)).toEqual(["session", "session", "activity"]);
    const [a, b, r] = chips;
    if (a.type !== "session" || b.type !== "session" || r.type !== "activity") throw new Error("types");
    expect([a.plannedTss, b.plannedTss]).toEqual([Math.round(a.session.targetTss), null]);
    expect([a.icon, a.tss, a.movedFrom, a.movable, a.color]).toEqual(["✓", 65, "Mon", false, SWEET_SPOT_COLOR]);
    expect([a.doneMin, b.doneMin]).toEqual([60, null]);
    expect([b.icon, b.eased, b.movable, b.color, b.tss]).toEqual(["✕", true, true, ZONES[4].color, 70]);
    expect([r.id, r.title, r.tss, r.durationMin, r.color]).toEqual(["R2", "Activity", null, 31, ACTIVITY_COLOR]);
    expect(dayChips(cal, "2026-11-25")).toEqual([]);
  });

  it("missed icon and labels", () => {
    const cal = { sessions: [session({ id: "A" })], states: [state("A", "missed")], activities: [] };
    const [c] = dayChips(cal, "2026-11-24");
    expect(c.type === "session" && c.icon).toBe("!");
    expect(durationText(45)).toBe("45 min");
    expect(durationText(90)).toBe("1 h 30");
    expect(durationText(120)).toBe("2 h");
    expect(kindText({ type: "workout", workoutKind: "vo2max" })).toMatch(/VO2/i);
    expect(kindText({ type: "event" })).toBe("Event");
    expect(kindText({ type: "library", workoutId: "x" }, "threshold")).toBe("Threshold");
  });

  it("workouts can be ridden, target-only sessions only when eased", () => {
    expect(canRide({ kind: { type: "workout", workoutKind: "vo2max" }, easedFrom: null })).toBe(true);
    expect(isTargetOnly({ kind: { type: "event" } })).toBe(true);
    expect(canRide({ kind: { type: "event" }, easedFrom: null })).toBe(false);
    expect(canRide({ kind: { type: "event" }, easedFrom: {} as PlannedSession["easedFrom"] })).toBe(true);
    expect(canRide({ kind: { type: "ftpTest" }, easedFrom: null })).toBe(true);
  });
});

describe("week totals", () => {
  const TODAY = "2026-12-20"; // another week
  const days = weekDays("2026-11-24");
  const week: PlanWeek = { index: 2, start: "2026-11-23", phase: "build", targetTss: 320, targetMin: 330 };
  const base = {
    sessions: [session({ id: "A", targetTss: 70, durationMin: 60 }), session({ id: "B", targetTss: 40, durationMin: 45, skipped: true }), session({ id: "C", date: "2026-12-01" })],
    states: [],
    activities: [act({ load: 52, movingS: 3000 }), act({ id: "R2", day: "2026-11-29", load: null, movingS: 600 }), act({ id: "R3", day: "2026-11-30" })],
  };

  it("uses the plan week's targets when there is one", () => {
    const t = weekTotals({ ...base, weeks: [week] }, days, TODAY);
    expect(t).toEqual({ week, current: false, plannedTss: 320, plannedMin: 330, doneTss: 52, doneMin: 60 });
  });

  it("else sums the live, not-skipped sessions", () => {
    const t = weekTotals({ ...base, weeks: [] }, days, TODAY);
    expect([t.week, t.plannedTss, t.plannedMin]).toEqual([null, 70, 60]);
  });

  it("projects the current week: ridden + still to ride", () => {
    const sessions = [
      session({ id: "past", date: "2026-11-23", targetTss: 99, durationMin: 99 }),
      session({ id: "done", date: "2026-11-24", targetTss: 99, durationMin: 99 }),
      session({ id: "today", date: "2026-11-24", targetTss: 20, durationMin: 30 }),
      session({ id: "later", date: "2026-11-27", targetTss: 70, durationMin: 60 }),
      session({ id: "skipped", date: "2026-11-28", targetTss: 40, durationMin: 45, skipped: true }),
    ];
    const t = weekTotals({ ...base, sessions, states: [state("done", "done", "R")], weeks: [week] }, days, "2026-11-24");
    expect(t).toEqual({ week, current: true, plannedTss: 52 + 90, plannedMin: 60 + 90, doneTss: 52, doneMin: 60 });
    // today's missed (ridden without it, made up later) is not counted with its make-up
    const missed = weekTotals({ ...base, sessions, states: [state("done", "done", "R"), state("today", "missed")], weeks: [week] }, days, "2026-11-24");
    expect([missed.plannedTss, missed.plannedMin]).toEqual([52 + 70, 60 + 60]);
  });
});

describe("totals of the weeks shown", () => {
  const days = viewWeeks("2026-11-17").flat(); // 9 Nov to 6 Dec
  const cal = {
    sessions: [
      session({ id: "A", date: "2026-11-24", targetTss: 70, durationMin: 60 }),
      session({ id: "B", date: "2026-11-25", targetTss: 40, durationMin: 45, skipped: true }),
      session({ id: "C", date: "2026-11-09", targetTss: 30, durationMin: 30 }),
      session({ id: "D", date: "2026-10-28", targetTss: 99, durationMin: 99 }),
      session({ id: "E", date: "2026-12-07", targetTss: 99, durationMin: 99 }),
    ],
    activities: [
      act({ day: "2026-11-24", load: 52, movingS: 3000 }),
      act({ id: "R2", day: "2026-11-10", load: null, movingS: 600 }),
      act({ id: "R3", day: "2026-12-07", load: 80, movingS: 7200 }),
    ],
  };

  it("sums only the days shown", () => {
    expect(viewTotals(cal, days)).toEqual({ plannedTss: 100, plannedMin: 90, doneTss: 52, doneMin: 60 });
  });

  it("is empty without data", () => {
    expect(viewTotals(cal, viewWeeks("2027-03-10").flat())).toEqual({ plannedTss: 0, plannedMin: 0, doneTss: 0, doneMin: 0 });
  });
});

describe("compact hours", () => {
  it("formats minutes, whole hours and mixed", () => {
    expect([compactHours(0), compactHours(45), compactHours(240), compactHours(90), compactHours(125.4)]).toEqual(["0m", "45m", "4h", "1h30", "2h05"]);
  });
});

describe("move targets", () => {
  it("never into the past", () => {
    expect(canTarget("2026-11-22", "2026-11-23")).toBe(false);
    expect(canTarget("2026-11-23", "2026-11-23")).toBe(true);
  });
});

describe("drag", () => {
  it("mouse drags after a few pixels", () => {
    expect(pressDecision({ pointerType: "mouse", dx: 2, dy: 2, heldMs: 900 })).toBe("wait");
    expect(pressDecision({ pointerType: "mouse", dx: 6, dy: 0, heldMs: 10 })).toBe("drag");
  });

  it("touch needs a long press; moving first is a scroll", () => {
    expect(pressDecision({ pointerType: "touch", dx: 0, dy: 3, heldMs: 100 })).toBe("wait");
    expect(pressDecision({ pointerType: "touch", dx: 0, dy: 30, heldMs: 100 })).toBe("cancel");
    expect(pressDecision({ pointerType: "touch", dx: 1, dy: 1, heldMs: LONG_PRESS_MS })).toBe("drag");
    expect(pressDecision({ pointerType: "touch", dx: 40, dy: 0, heldMs: LONG_PRESS_MS + 50 })).toBe("drag");
  });

  it("drop target: the cell under the point, else the nearest close one", () => {
    const cells = [
      { day: "A", left: 0, top: 0, right: 100, bottom: 300 },
      { day: "B", left: 108, top: 0, right: 208, bottom: 300 },
    ];
    expect(dropTarget(50, 10, cells)).toBe("A");
    expect(dropTarget(150, 299, cells)).toBe("B");
    expect(dropTarget(106, 100, cells)).toBe("B"); // in the gap, nearer B
    expect(dropTarget(103, 100, cells)).toBe("A");
    expect(dropTarget(500, 100, cells)).toBeNull();
  });
});


describe("loadBar", () => {
  it("is full when the plan is met, part-filled under it", () => {
    expect(loadBar(60, 60)).toEqual({ done: 100, extra: 0, diff: "±0", tooMuch: false });
    const b = loadBar(45, 54);
    expect([Math.round(b.done), b.extra, b.diff, b.tooMuch]).toEqual([83, 0, "−9", false]);
  });
  it("over the plan, shrinks the planned part and adds the extra", () => {
    const b = loadBar(106, 90);
    expect(b.done + b.extra).toBeCloseTo(100);
    expect([Math.round(b.done), b.diff, b.tooMuch]).toEqual([85, "+16", true]);
    expect(loadBar(98, 96).tooMuch).toBe(false);
  });
  it("compares times too", () => {
    expect(loadBar(384, 255, compactHours).diff).toBe("+2h09");
    expect(loadBar(90, 120, compactHours).diff).toBe("−30m");
  });
});
