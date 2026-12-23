import { describe, expect, it } from "vitest";
import {
  clampHours, DEFAULT_TRAINING, profileHeadline, nextStep, prevStep, profileOf, profileSummary, sanitize, stepHours, stepProblem,
  toggleWeakSpot, WIZARD_STEPS, type TrainingProfile,
} from "./training";

const p = (patch: Partial<TrainingProfile> = {}): TrainingProfile => ({ ...DEFAULT_TRAINING, ...patch });

describe("training profile helpers", () => {
  it("clamps and steps hours on the 0.5 h grid", () => {
    expect(clampHours(7.3)).toBe(7.5);
    expect(clampHours(1)).toBe(2);
    expect(clampHours(40)).toBe(20);
    expect(clampHours(NaN)).toBe(6);
    expect(stepHours(6, 1)).toBe(6.5);
    expect(stepHours(2, -1)).toBe(2);
    expect(stepHours(20, 1)).toBe(20);
  });

  it("toggles weak spots, at most three", () => {
    let l = toggleWeakSpot([], "sprint");
    l = toggleWeakSpot(l, "surges");
    l = toggleWeakSpot(l, "endurance");
    expect(l).toEqual(["sprint", "surges", "endurance"]);
    expect(toggleWeakSpot(l, "vo2max")).toBe(l);
    expect(toggleWeakSpot(l, "surges")).toEqual(["sprint", "endurance"]);
  });

  it("sanitizes like Rust", () => {
    const s = sanitize({ weeklyHours: 25, weakSpots: ["sprint", "sprint", "bogus" as never, "surges", "endurance", "vo2max"] });
    expect(s.weeklyHours).toBe(20);
    expect(s.weakSpots).toEqual(["sprint", "surges", "endurance"]);
    expect(sanitize(null)).toEqual(DEFAULT_TRAINING);
    expect(profileOf({ ...p({ goal: "crits" }), updatedAt: 5 })).toEqual(p({ goal: "crits" }));
  });

  it("strength is on unless turned off", () => {
    expect(sanitize({ weeklyHours: 6 }).strength).toBe(true);
    expect(profileOf({ ...p({ strength: false }), updatedAt: 5 }).strength).toBe(false);
  });

  it("validates wizard steps", () => {
    expect(WIZARD_STEPS.length).toBe(4);
    expect(stepProblem(0, p())).toBeNull();
    expect(stepProblem(0, p({ weeklyHours: 1 }))).toMatch(/Hours/);
    expect(stepProblem(0, p({ experience: "x" as never }))).toMatch(/experience/);
    expect(stepProblem(1, p({ goal: "x" as never }))).toMatch(/goal/);
    expect(stepProblem(2, p({ weakSpots: ["sprint", "surges", "endurance", "vo2max"] }))).toMatch(/at most 3/);
    expect(stepProblem(3, p())).toBeNull();
    expect(stepProblem(9, p())).not.toBeNull();
  });

  it("moves between steps", () => {
    expect(nextStep(0, p())).toBe(1);
    expect(nextStep(0, p({ weeklyHours: 0 }))).toBe(0);
    expect(nextStep(3, p())).toBe("done");
    expect(prevStep(0)).toBe(0);
    expect(prevStep(2)).toBe(1);
  });

  it("summarizes a profile on one line", () => {
    expect(profileSummary(p())).toBe("6 h/week, 1–3 years, General fitness, All-rounder, no cadence drills");
    expect(
      profileSummary(p({ weeklyHours: 7.5, goal: "raiseFtp", weakSpots: ["sprint", "sustainedPower"], cadenceDrills: true })),
    ).toBe("7.5 h/week, 1–3 years, Raise FTP, All-rounder, weak: Sprint, Sustained power, cadence drills on");
  });
});

describe("profileHeadline", () => {
  it("is the goal, the rider type and the weekly hours", () => {
    expect(profileHeadline({ ...DEFAULT_TRAINING, goal: "crits", riderType: "climber", weeklyHours: 9.5 })).toBe("Crits, Climber, 9.5 h/week");
    expect(profileHeadline(DEFAULT_TRAINING)).toBe("General fitness, All-rounder, 6 h/week");
  });
});
