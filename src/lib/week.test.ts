import { describe, expect, it } from "vitest";
import type { PlannedSession } from "./plan";
import { canShorten, changeText, shortTimes, wasText } from "./week";

const s = (title: string, durationMin: number, targetTss = 50, type = "workout") =>
  ({ title, durationMin, targetTss, skipped: false, kind: { type } }) as unknown as PlannedSession;

describe("shortTimes", () => {
  it("offers up to four shorter times", () => {
    expect(shortTimes(75)).toEqual([30, 45, 60]);
    expect(shortTimes(105)).toEqual([45, 60, 75, 90]);
    expect(shortTimes(150)).toEqual([30, 60, 90, 120]);
    expect(shortTimes(30)).toEqual([20]);
    expect(shortTimes(20)).toEqual([]);
  });
  it("is for generated rides", () => {
    expect(canShorten(s("Endurance", 60))).toBe(true);
    expect(canShorten(s("Ramp test", 60, 50, "ftpTest"))).toBe(false);
  });
});

describe("wasText", () => {
  it("names what changed", () => {
    expect(wasText([s("Long ride", 150)], [s("Long ride", 120)])).toBe("was 2 h 30");
    expect(wasText([s("Endurance", 60, 40)], [s("Endurance", 60, 45)])).toBe("was 40 TSS");
    expect(wasText([s("VO2max", 60)], [])).toBe("was VO2max");
    expect(wasText([], [s("VO2max", 60)])).toBe("was rest");
    expect(wasText([s("VO2max", 60)], [s("Legs", 25, 0, "strength")])).toBe("was VO2max");
  });
});

describe("changeText", () => {
  const days = (...d: string[]) => d.map((date) => ({ date }));
  it("names the other days that adapted", () => {
    expect(changeText({ type: "move", id: "a", date: "2026-12-24" }, days("2026-12-23", "2026-12-24", "2026-12-25"), "2026-12-23"))
      .toBe("Moved to Thursday. Fri adapted too.");
    expect(changeText({ type: "shorten", id: "a", minutes: 45 }, days("2026-12-23"), "2026-12-23")).toBe("Shortened to 45 min.");
    expect(changeText({ type: "skip", id: "a" }, days("2026-12-23", "2026-12-24", "2026-12-26"), "2026-12-23"))
      .toBe("Skipped. Thu and Sat adapted too.");
  });
  it("says when new times change nothing", () => {
    expect(changeText({ type: "slots", days: [] }, [])).toBe("Times saved. The plan stays the same.");
  });
});
