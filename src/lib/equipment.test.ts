import { describe, expect, it } from "vitest";
import { DEFAULT_EQUIPMENT, equipmentText, parseWeight, toggleWeight, weightChoices } from "./equipment";
import { nextLine, type Movement, type PlannedExercise } from "./strength";
import { DEFAULT_TRAINING, profileOf, sanitize } from "./training";

describe("equipment", () => {
  it("says what there is", () => {
    expect(equipmentText(null)).toBe("Not set: a pull-up bar and a chair");
    expect(equipmentText(DEFAULT_EQUIPMENT)).toBe("Pull-up bar, bench or chair");
    expect(equipmentText({ ...DEFAULT_EQUIPMENT, pullUpBar: false, bench: false })).toBe("Nothing: your own weight");
    expect(equipmentText({ ...DEFAULT_EQUIPMENT, dumbbells: [8, 16], kettlebells: [12], pullUpBar: false })).toBe("Bench or chair, dumbbells 8 to 16 kg, kettlebells 12 kg");
  });
  it("picks weights, the rider's own too", () => {
    expect(toggleWeight([8, 12], 10)).toEqual([8, 10, 12]);
    expect(toggleWeight([8, 10], 8)).toEqual([10]);
    expect(weightChoices("kettlebells", [14])).toContain(14);
    expect([parseWeight("12,5"), parseWeight("7.3"), parseWeight("0"), parseWeight("abc"), parseWeight(" ")]).toEqual([12.5, 7.5, null, null, null]);
  });
  it("stays in the training profile", () => {
    expect(sanitize({}).equipment).toBeNull();
    const e = { ...DEFAULT_EQUIPMENT, band: true };
    expect(profileOf({ ...DEFAULT_TRAINING, equipment: e, updatedAt: 1 }).equipment).toEqual(e);
  });
});

describe("what comes next", () => {
  const ex = (label: string, reps: number, loadG?: number): PlannedExercise => ({ exercise: label, label, cue: "", sets: 3, work: { reps }, perSide: false, restS: 90, loadG });
  const m = (next: PlannedExercise | null, sessionsLeft = 1): Movement =>
    ({ title: "Squat", session: "legs", current: true, now: ex("Goblet squat", 12, 8000), next, sessionsLeft, rungs: [], at: 0 });
  it("names the exercise only when it changes", () => {
    expect(nextLine(m(ex("Goblet squat", 8, 12500)))).toBe("After the next session: 3 × 8 at 12.5 kg");
    expect(nextLine(m(ex("Pistol squat", 8), 2))).toBe("After 2 sessions: Pistol squat, 3 × 8");
    expect(nextLine(m(null))).toContain("hardest");
  });
});
