import { describe, expect, it } from "vitest";
import type { Calendar, PlannedSession, SessionStatus, TodaySession } from "./plan";
import { effortText, mainRide, mainSetText, weekLoads, weekMarks } from "./todayView";

const TODAY = "2026-12-22"; // a Tuesday

const session = (id: string, date: string, over: Partial<PlannedSession> = {}) =>
  ({ id, date, plannedDate: date, title: id, kind: { type: "workout", workoutKind: "endurance" }, durationMin: 90, targetTss: 60, skipped: false, ...over }) as PlannedSession;
const strength = { type: "strength", exercises: [] } as unknown as PlannedSession["kind"];

function cal(items: [PlannedSession, SessionStatus][], activities: { id: string; day: string; sport: string }[] = []) {
  return {
    sessions: items.map(([s]) => s),
    states: items.map(([s, status]) => ({ id: s.id, status, activityId: null, doneTss: null, canEase: true })),
    activities,
  } as unknown as Pick<Calendar, "sessions" | "states" | "activities">;
}
const today = (id: string, status: SessionStatus, over: Partial<PlannedSession> = {}) =>
  ({ ...session(id, TODAY, over), state: { id, status }, signals: [] }) as unknown as TodaySession;

describe("weekMarks", () => {
  it("runs Monday to Sunday and marks today", () => {
    const w = weekMarks(cal([]), TODAY);
    expect(w.map((d) => d.letter).join("")).toBe("MTWTFSS");
    expect([w[0].day, w[6].day]).toEqual(["2026-12-21", "2026-12-27"]);
    expect(w.filter((d) => d.today).map((d) => d.day)).toEqual([TODAY]);
    expect(w.every((d) => d.mark === "rest")).toBe(true);
  });

  it("tells ridden, missed, planned and rest apart", () => {
    const mark = (c: ReturnType<typeof cal>, i: number) => weekMarks(c, TODAY)[i].mark;
    expect(mark(cal([[session("a", "2026-12-21"), "done"]]), 0)).toBe("ridden");
    expect(mark(cal([[session("a", "2026-12-21"), "missed"]]), 0)).toBe("missed");
    expect(mark(cal([[session("a", TODAY), "today"]]), 1)).toBe("planned");
    expect(mark(cal([[session("a", "2026-12-23"), "planned"]]), 2)).toBe("planned");
    expect(mark(cal([[session("a", "2026-12-23", { skipped: true }), "skipped"]]), 2)).toBe("rest");
  });

  it("counts a ride no session matched, not strength or another sport", () => {
    const day = "2026-12-21";
    const act = (sport: string) => cal([], [{ id: "x", day, sport }]);
    expect(weekMarks(act("cycling"), TODAY)[0].mark).toBe("ridden");
    expect(weekMarks(act("strength"), TODAY)[0].mark).toBe("rest");
    expect(weekMarks(cal([[session("s", day, { kind: strength }), "done"]]), TODAY)[0].mark).toBe("rest");
  });
});

describe("mainRide", () => {
  it("puts the next ride to do first, then a done one, then a skipped one", () => {
    const [done, next, skipped] = [today("d", "done"), today("n", "today"), today("s", "skipped", { skipped: true })];
    expect(mainRide([done, skipped, next]).main?.id).toBe("n");
    expect(mainRide([skipped, done])).toEqual({ main: done, others: [skipped] });
    expect(mainRide([skipped]).main?.id).toBe("s");
    expect(mainRide([])).toEqual({ main: null, others: [] });
  });
});

it("marks the days of another week", () => {
  const c = cal([[session("mon", "2026-12-28"), "planned"]]);
  const w = weekMarks(c, TODAY, "2026-12-28");
  expect(w.map((d) => d.mark)).toEqual(["planned", "rest", "rest", "rest", "rest", "rest", "rest"]);
  expect(w.some((d) => d.today)).toBe(false);
});

it("writes the lines under a title", () => {
  expect(effortText({ durationMin: 90, targetTss: 91.6 })).toBe("1 h 30, 92 TSS");
  expect(mainSetText({ mainSet: "4 × 8 min @ 98 %", mainSetPower: [0.98, 0.98] }, 250)).toBe("4 × 8 min at 245 W");
  expect(mainSetText({ mainSet: "Ramp test", mainSetPower: null }, 250)).toBe("Ramp test");
  expect(mainSetText({ mainSet: "", mainSetPower: null }, 250)).toBeNull();
  expect(mainSetText(null, 250)).toBeNull();
});

describe("weekLoads", () => {
  it("lists the week's loads in order, without the empty ones", () => {
    const a = (day: string, load: number | null) => ({ day, load }) as Calendar["activities"][number];
    // 2026-12-22 is a Tuesday
    const activities = [a("2026-12-22", 93), a("2026-12-20", 70), a("2026-12-21", 62), a("2026-12-21", null), a("2026-12-28", 50)];
    expect(weekLoads({ activities }, "2026-12-22")).toEqual([62, 93]);
  });
});
