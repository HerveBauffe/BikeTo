import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { countable, doseLine, type PlannedExercise } from "./strength";
import type { ActivityBrief, PlannedSession } from "./plan";

const ex = (p: Partial<PlannedExercise>): PlannedExercise => ({
  exercise: "SQUAT/AIR_SQUAT", label: "Air squat", cue: "", sets: 3, work: { reps: 8 }, perSide: false, restS: 75, ...p,
});

describe("doseLine", () => {
  it("sets, target, side and rest", () => {
    expect(doseLine(ex({}))).toBe("3 × 8, rest 1:15");
    expect(doseLine(ex({ label: "Lunge", perSide: true }))).toBe("3 × 8 each side, rest 1:15");
    expect(doseLine(ex({ label: "Plank", work: { seconds: 20 }, restS: 45 }))).toBe("3 × 20 s, rest 45 s");
    expect(doseLine(ex({ restS: 60 }))).toBe("3 × 8, rest 1:00");
  });
  it("one set has no count and no rest", () => {
    expect(doseLine(ex({ sets: 1, label: "Leg swings", work: { reps: 10 }, perSide: true }))).toBe("10 each side");
    expect(doseLine(ex({ restS: 0 }))).toBe("3 × 8");
  });
});

describe("countable", () => {
  it("strength workouts for strength, rides for the rest", () => {
    const a = (id: string, sport: ActivityBrief["sport"]) => ({ id, sport }) as ActivityBrief;
    const all = [a("R", "cycling"), a("G", "strength")];
    const s = (type: string) => ({ kind: { type } }) as PlannedSession;
    expect(countable(s("strength"), all).map((x) => x.id)).toEqual(["G"]);
    expect(countable(s("ftpTest"), all).map((x) => x.id)).toEqual(["R"]);
  });
});
