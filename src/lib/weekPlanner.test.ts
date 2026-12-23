import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { calendarDay, isRideSlot, sameSlot, type DaySlot, type SessionWithState, type WindowDay } from "./plan";
import {
  changedDays, dayFit, draftOf, emptyDayLabel, isUnusual, plannedMinutes, resetNote, riddenOn, slotText, windowTotals,
} from "./weekPlanner";

const ride = (minutes: number): DaySlot => ({ ride: true, minutes });
const rest = (minutes = 60): DaySlot => ({ ride: false, minutes });

function sess(id: string, min: number, status: SessionWithState["state"]["status"] = "planned", skipped = false): SessionWithState {
  return {
    id, updatedAt: 1, deleted: false, planId: "p", date: "2026-11-23", plannedDate: "2026-11-23", role: "easy",
    kind: { type: "workout", workoutKind: "endurance" }, title: id, durationMin: min, targetTss: 50, intensity: 2,
    workout: null, formatId: null, skipped, activityId: null, easedFrom: null, pinned: false, autoNote: null, forEvent: null,
    state: { id, status, activityId: null, doneTss: null, canEase: true },
  };
}

function day(date: string, slot: DaySlot, usual: DaySlot | null = slot, sessions: SessionWithState[] = []): WindowDay {
  return { date, slot, usual, overridden: !!usual && !sameSlot(slot, usual), sessions };
}

describe("slots", () => {
  it("compares like src-tauri: rest is rest whatever its minutes", () => {
    expect(sameSlot(rest(60), rest(90))).toBe(true);
    expect(sameSlot(rest(), ride(0))).toBe(true);
    expect(sameSlot(ride(60), ride(60))).toBe(true);
    expect(sameSlot(ride(60), ride(75))).toBe(false);
    expect(isRideSlot(ride(0))).toBe(false);
  });

  it("empty day: off, planned rest or nothing", () => {
    expect(emptyDayLabel(rest(), true, 0)).toBe("Off");
    expect(emptyDayLabel(rest(), false, 0)).toBe("Off");
    expect(emptyDayLabel(ride(60), true, 0)).toBe("Rest");
    expect(emptyDayLabel(ride(60), true, 1)).toBeNull();
    expect(emptyDayLabel(ride(60), false, 0)).toBeNull();
    expect(emptyDayLabel(ride(60), true, 0, true)).toBeNull();
  });

  it("labels", () => {
    expect(slotText(rest())).toBe("Off");
    expect(slotText(ride(90))).toBe("1 h 30");
    expect(slotText(ride(120))).toBe("2 h");
    expect(slotText(null)).toBe("");
  });
});

describe("window edits", () => {
  const days = [day("2026-11-22", ride(90)), day("2026-11-23", rest()), day("2026-11-24", ride(60), ride(60))];

  it("sends only the days that changed", () => {
    const draft = draftOf(days);
    expect(changedDays(days, draft)).toEqual([]);
    draft[1] = ride(60);
    draft[2] = { ...draft[2], minutes: 75 };
    expect(changedDays(days, draft)).toEqual([
      { date: "2026-11-23", slot: ride(60) },
      { date: "2026-11-24", slot: ride(75) },
    ]);
    // Rest with other minutes is no change.
    const d2 = draftOf(days);
    d2[1] = rest(120);
    expect(changedDays(days, d2)).toEqual([]);
    // The draft is a copy.
    draft[0].minutes = 15;
    expect(days[0].slot.minutes).toBe(90);
  });

  it("knows the usual slot", () => {
    const d = day("2026-11-24", rest(), ride(60));
    expect(isUnusual(d, d.slot)).toBe(true);
    expect(isUnusual(d, ride(60))).toBe(false);
    expect(isUnusual(day("2026-11-24", rest(), null), ride(60))).toBe(false);
  });

  it("planned minutes and fit", () => {
    const d = day("2026-11-24", ride(60), ride(60), [sess("a", 45), sess("b", 30, "skipped", true), sess("c", 60, "missed")]);
    expect(plannedMinutes(d)).toBe(45);
    expect(dayFit(d, ride(60))).toBe("ok");
    expect(dayFit(d, ride(30))).toBe("over");
    expect(dayFit(d, rest())).toBe("rest");
    expect(dayFit(day("x", rest()), rest())).toBe("ok");
    // Done sessions count.
    expect(plannedMinutes(day("x", rest(), rest(), [sess("d", 50, "done")]))).toBe(50);
  });

  it("totals", () => {
    const d = [day("a", ride(60), ride(60), [sess("a", 60)]), day("b", rest()), day("c", ride(90))];
    expect(windowTotals(d, draftOf(d))).toEqual({ rides: 2, available: 150, planned: 60 });
  });


  it("calendar day lookup", () => {
    const cal = { days: [{ date: "2026-11-22", slot: ride(60), overridden: true }] };
    expect(calendarDay(cal, "2026-11-22")?.overridden).toBe(true);
    expect(calendarDay(cal, "2026-11-23")).toBeUndefined();
    expect(calendarDay({ days: undefined as never }, "2026-11-23")).toBeUndefined();
  });
});

describe("week actions", () => {
  it("words the reset result", () => {
    expect(resetNote(0)).toMatch(/Nothing to reset/);
    expect(resetNote(1)).toBe("1 session back to the plan.");
    expect(resetNote(3)).toBe("3 sessions back to the plan.");
  });
});

describe("strength (D-63)", () => {
  it("takes no riding time", () => {
    const legs: SessionWithState = { ...sess("L", 40), role: "strength", kind: { type: "strength", session: "legs", exercises: [] } };
    expect(plannedMinutes({ sessions: [sess("A", 60), legs] })).toBe(60);
    expect(dayFit({ sessions: [sess("A", 60), legs] }, ride(60))).toBe("ok");
    const done: SessionWithState = { ...legs, state: { ...legs.state, status: "done" } };
    expect(riddenOn({ sessions: [sess("A", 60), done] })).toBe(false);
    expect(riddenOn({ sessions: [sess("A", 60, "done"), legs] })).toBe(true);
  });
});
