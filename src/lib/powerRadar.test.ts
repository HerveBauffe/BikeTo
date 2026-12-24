import { describe, expect, it } from "vitest";
import { RADAR_DURATIONS, arc, groupPct, onCircle, polygon, radar, reference } from "./powerRadar";

const pt = (durationS: number, watts: number) => ({ durationS, watts, activityId: `a${durationS}`, startTime: 0 });

describe("power radar", () => {
  it("reads the reference between its points", () => {
    expect(reference(60)).toBeCloseTo(11.5);
    expect(reference(300)).toBeCloseTo(7.6);
    expect(reference(3600)).toBeCloseTo(6.4);
    const all = RADAR_DURATIONS.map(reference);
    expect(all).toEqual([...all].sort((a, b) => b - a));
  });
  it("puts the strongest duration on the rim and the rest in proportion", () => {
    const best = RADAR_DURATIONS.map((s) => pt(s, reference(s) * (s === 300 ? 50 : 40)));
    const s = radar(best, [pt(300, reference(300) * 25)])!;
    expect(s).toHaveLength(12);
    expect(s.find((k) => k.durationS === 300)).toMatchObject({ bestR: 1, group: "attack" });
    expect(s.find((k) => k.durationS === 300)!.recentR).toBeCloseTo(0.5);
    expect(s.find((k) => k.durationS === 15)!.bestR).toBeCloseTo(0.8);
    expect(s.find((k) => k.durationS === 15)!.recentR).toBe(0);
  });
  it("needs three durations for a shape", () => {
    expect(radar([pt(15, 900), pt(60, 500)], [])).toBeNull();
    expect(radar([], [])).toBeNull();
  });
  it("compares a group over the durations both have", () => {
    const s = radar([pt(15, 1000), pt(30, 600), pt(60, 500)], [pt(15, 900), pt(60, 400)])!;
    expect(groupPct(s, "sprint")).toBeCloseTo(85);
    expect(groupPct(s, "climb")).toBeNull();
  });
  it("draws from the top, clockwise", () => {
    expect(onCircle(100, 50, 0)).toEqual([100, 50]);
    expect(onCircle(100, 50, 0.25)[0]).toBeCloseTo(150);
    expect(polygon(10, 10, [1, 0, 1, 0])).toBe("10.0,0.0 10.0,10.0 10.0,20.0 10.0,10.0");
    expect(arc(0, 1, 0, 0.25)).toBe("M0.00,-1.00A1,1 0 0 1 1.00,-0.00");
  });
});
