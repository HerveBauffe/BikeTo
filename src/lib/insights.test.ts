import { describe, expect, it } from "vitest";
import type { Insight, Metric, Status } from "./analytics";
import { GAUGE, gaugePos, insightCopy, insightValue } from "./insights";

const METRICS: Metric[] = ["form", "ramp", "monotony", "strain", "restDays"];
const mk = (metric: Metric, value: number | null, status: Status | null, reference: number | null = null, pct: number | null = null): Insight =>
  ({ metric, value, reference, pct, status });

describe("insightCopy", () => {
  it("gives the advice for the status", () => {
    const c = insightCopy(mk("monotony", 2.3, "high"));
    expect(c.advice).toBe("Your days are too alike. Add a rest day and keep easy rides truly easy.");
    expect(c.verdict).toBe("Above the optimal range");
    expect(c.pill).toBe("High");
  });

  it("strain without a reference says the history is too short", () => {
    const c = insightCopy(mk("strain", 900, null));
    expect(c.verdict).toBe("Not enough history yet (4 weeks needed)");
    expect(c.advice).toBeNull();
    expect(c.pill).toBeNull();
  });

  it("strain gives the rider's own range when there is a reference", () => {
    expect(insightCopy(mk("strain", 900, "good", 801)).own).toBe("yours: 641–961");
    // The range stands on its own, even in a week without a value.
    expect(insightCopy(mk("strain", null, null, 800)).own).toBe("yours: 640–960");
    expect(insightCopy(mk("strain", 900, null)).own).toBeNull();
    expect(insightCopy(mk("monotony", 1, "good")).own).toBeNull();
  });

  it("a missing value keeps the meaning and range, with no verdict", () => {
    for (const m of METRICS) {
      const c = insightCopy(mk(m, null, null));
      expect([c.verdict, c.advice, c.pill]).toEqual([null, null, null]);
      expect(c.meaning).not.toBe("");
      expect(c.range).not.toBe("");
    }
  });

  it("good: in the optimal range, no advice", () => {
    for (const m of METRICS) {
      const c = insightCopy(mk(m, 1, "good", 1));
      expect([c.verdict, c.advice]).toEqual(["In the optimal range", null]);
    }
  });

  it("no rest day is below the range, and does not read as 'High'", () => {
    const c = insightCopy(mk("restDays", 0, "high"));
    expect(c.verdict).toBe("Below the optimal range");
    expect(c.pill).toBe("Too few");
    expect(insightCopy(mk("restDays", 4, "low")).verdict).toBe("Above the optimal range");
  });

  it("form uses its band's label and hint, and neutral isn't called fresh", () => {
    expect(insightCopy(mk("form", 12, "low", null, 15)).pill).toBe("Fresh");
    expect(insightCopy(mk("form", 30, "low", null, 25)).pill).toBe("Transition");
    expect(insightCopy(mk("form", 12, "low", null, 15)).advice).toMatch(/^Fresh\. /);
    const n = insightCopy(mk("form", -5, "low", null, -8));
    expect(n.pill).toBe("Neutral");
    expect(n.advice).not.toMatch(/fresh\. a good time/i);
    expect(insightCopy(mk("form", -35, "high", null, -40)).advice).toBe("Rest or ride easy until form is above −35 %.");
  });
});

describe("gauge", () => {
  it("every metric has increasing bands up to max", () => {
    for (const m of METRICS) {
      const g = GAUGE[m];
      const edges = [g.min, ...g.bands.map((b) => b.to)];
      expect(edges).toEqual([...edges].sort((a, b) => a - b));
      expect(new Set(edges).size).toBe(edges.length);
      expect(edges.at(-1)).toBe(g.max);
    }
  });

  it("places the marker, clamped; strain by its ratio to the reference", () => {
    expect(gaugePos(mk("monotony", 1.5, "caution"))).toBeCloseTo(50);
    expect(gaugePos(mk("monotony", 9, "high"))).toBe(100);
    expect(gaugePos(mk("form", -90, "high", null, -90))).toBe(0);
    expect(gaugePos(mk("form", -20, "good", null, -10))).toBeCloseTo(50);
    expect(gaugePos(mk("strain", 1000, "good", 1000))).toBeCloseTo(50);
    expect(gaugePos(mk("strain", 1000, null))).toBeNull();
    expect(gaugePos(mk("monotony", null, null))).toBeNull();
  });
});

describe("insightValue", () => {
  it("formats each metric", () => {
    expect(insightValue(mk("form", -22.4, "good", null, -33.2))).toBe("−22 (−33 %)");
    expect(insightValue(mk("ramp", 3.24, "good"))).toBe("+3.2 / week");
    expect(insightValue(mk("strain", 812.6, "good", 800))).toBe("813");
    expect(insightValue(mk("restDays", 2, "good"))).toBe("2 in 7 days");
    expect(insightValue(mk("monotony", null, null))).toBe("—");
  });
});
