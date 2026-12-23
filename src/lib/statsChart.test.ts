import { describe, expect, it } from "vitest";
import type { Totals } from "./analytics";
import { change, clampEnd, formatMetric, metricValue, niceTicks, seriesMax, stepPath, valueOn, yearColors } from "./statsChart";

const totals = (p: Partial<Totals> = {}): Totals => ({ movingS: 0, distanceM: 0, ascentM: 0, count: 0, ...p });

describe("ticks and formats", () => {
  it("ticks start at 0 with round steps", () => {
    expect(niceTicks(317)).toEqual([0, 100, 200, 300, 400]);
    expect(niceTicks(58)).toEqual([0, 20, 40, 60]);
    expect(niceTicks(0)).toEqual([0, 1]);
  });

  it("converts to the unit shown", () => {
    const t = totals({ movingS: 5400, distanceM: 16093.44, ascentM: 100 });
    expect(metricValue(t, "time", "km")).toBe(1.5);
    expect(metricValue(t, "distance", "km")).toBeCloseTo(16.09344);
    expect(metricValue(t, "distance", "mi")).toBeCloseTo(10);
    expect(metricValue(t, "ascent", "km")).toBe(100);
    expect(metricValue(t, "ascent", "mi")).toBeCloseTo(328.084);
  });

  it("formats each metric", () => {
    expect(formatMetric(12.5, "time", "km")).toBe("12h30");
    expect(formatMetric(1.9999, "time", "km")).toBe("2h");
    expect(formatMetric(0, "time", "km")).toBe("0h");
    expect(formatMetric(227.4, "distance", "km")).toBe("227 km");
    expect(formatMetric(227.4, "distance", "mi")).toBe("227 mi");
    // a fractional tick or a short total keeps its decimal
    expect(formatMetric(2.5, "distance", "km")).toBe("2.5 km");
    expect(formatMetric(7.5, "distance", "km")).toBe("7.5 km");
    expect(formatMetric(3.02, "distance", "km")).toBe("3 km");
    expect(formatMetric(12.5, "distance", "km")).toBe("13 km");
    expect(formatMetric(1240, "ascent", "km")).toBe("1\u00a0240 m");
    expect(formatMetric(12400.2, "ascent", "mi")).toBe("12\u00a0400 ft");
  });
});

describe("paths", () => {
  it("the cumulative line steps at each day and runs on flat", () => {
    const id = (v: number) => v;
    expect(stepPath([[1, 0], [5, 10], [40, 30]], 60, id, id)).toBe("M1,0H5V10H40V30H60");
    expect(stepPath([], 60, id, id)).toBe("");
  });
});

describe("years", () => {
  it("the newest year has the accent, and the colours don't repeat", () => {
    const c = yearColors([2026, 2025]);
    expect(c[2026]).toBe("var(--primary)");
    expect(c[2025]).not.toBe(c[2026]);
    // Whatever the order given; years past the palette are muted.
    const many = yearColors(Array.from({ length: 12 }, (_, i) => 2015 + i));
    expect(many[2026]).toBe("var(--primary)");
    expect(many[2015]).toBe("var(--muted)");
    const coloured = Object.values(many).filter((v) => v !== "var(--muted)");
    expect(new Set(coloured).size).toBe(coloured.length);
  });

  it("reads a cumulative curve on a given day", () => {
    const pts: [number, Totals][] = [[1, totals()], [5, totals({ count: 1 })], [40, totals({ count: 2 })]];
    expect(valueOn(pts, 4)?.count).toBe(0);
    expect(valueOn(pts, 5)?.count).toBe(1);
    expect(valueOn(pts, 200)?.count).toBe(2);
    expect(valueOn([], 3)).toBeNull();
  });

  it("change against the year before", () => {
    expect(change(112, 100)).toEqual({ dir: "up", label: "12 %" });
    expect(change(80, 100)).toEqual({ dir: "down", label: "20 %" });
    expect(change(100.1, 100)).toEqual({ dir: "same", label: "0 %" });
    expect(change(5, null)).toBeNull();
    expect(change(5, 0)).toBeNull();
  });
});

describe("weekly window", () => {
  it("stays within the weeks", () => {
    expect(clampEnd(200, 100, 12)).toBe(99);
    expect(clampEnd(3, 100, 12)).toBe(11);
    expect(clampEnd(50, 100, 12)).toBe(50);
    expect(clampEnd(0, 5, 12)).toBe(4); // fewer weeks than the window
  });

  it("the scale covers the values and is never flat", () => {
    expect(seriesMax([3, 9, 4])).toBe(9);
    expect(seriesMax([0, 0])).toBe(0);
    expect(seriesMax([])).toBe(0);
  });
});
