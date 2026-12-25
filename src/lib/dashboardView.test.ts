import { describe, expect, it } from "vitest";
import {
  SEILER, curveTicks, curveTickLabel, bucketMeans, dateTicks, domain,
  durationLabel, goalView, hasValues, hoursLabel, kmFrom, kmIn, linePath, linear, logScale,
  longDate, nearestIndex, nearestOf, niceStep, niceTicks, pctLabel, pickBests, rolling, shares, shortDate, signed, smoothingS, vsRange, withProjection,
  datedLabel, daysIn, homeWindow, panWindow, spanLabel, zoomWindow,
} from "./dashboardView";
import { shiftDay } from "./analytics";
import { stepIndex } from "./scrub";
import { ZONES } from "./chart";

describe("scales", () => {
  it("linear maps and inverts ranges", () => {
    const y = linear(0, 100, 200, 0);
    expect(y(0)).toBe(200);
    expect(y(50)).toBe(100);
    expect(y(100)).toBe(0);
    expect(linear(5, 5, 0, 10)(5)).toBe(5); // flat domain: middle
  });

  it("logScale spaces decades evenly", () => {
    const x = logScale(1, 1000, 0, 300);
    expect(x(1)).toBeCloseTo(0);
    expect(x(10)).toBeCloseTo(100);
    expect(x(1000)).toBeCloseTo(300);
  });

  it("nice steps and ticks", () => {
    expect(niceStep(17)).toBe(20);
    expect(niceStep(0.3)).toBe(0.5);
    expect(niceStep(2.2)).toBe(2.5);
    expect(niceTicks(0, 87, 4)).toEqual([0, 25, 50, 75, 100]);
    expect(niceTicks(-23, 61, 4)).toEqual([-25, 0, 25, 50, 75]);
    expect(niceTicks(0, 0)).toEqual([0]);
    expect(niceTicks(5, 5)).toContain(0);
  });

  it("padded domains keep zero", () => {
    const [lo, hi] = domain([10, 50]);
    expect(lo).toBe(0);
    expect(hi).toBeGreaterThan(50);
    const [lo2] = domain([-20, 40]);
    expect(lo2).toBeLessThan(-20);
    expect(domain([])).toEqual([0, 1.08]);
  });

  it("nearest index and value", () => {
    expect(nearestIndex(11, 0, 0, 100)).toBe(0);
    expect(nearestIndex(11, 54, 0, 100)).toBe(5);
    expect(nearestIndex(11, 500, 0, 100)).toBe(10);
    expect(nearestIndex(1, 50, 0, 100)).toBe(0);
    expect(nearestOf([1, 5, 60, 300, 1200], 250)).toBe(3);
  });

  it("steps a cursor within bounds", () => {
    expect(stepIndex(3, 1, 5)).toBe(4);
    expect(stepIndex(4, 1, 5)).toBe(4);
    expect(stepIndex(0, -7, 5)).toBe(0);
    expect(stepIndex(0, 1, 0)).toBe(0);
  });
});

describe("series", () => {
  it("line paths break on nulls", () => {
    const d = linePath([1, 2, null, 4], (i) => i * 10, (v) => v);
    expect(d).toBe("M0.0,1.0L10.0,2.0M30.0,4.0");
    expect(linePath([], (i) => i, (v) => v)).toBe("");
  });

  it("bucket means, null-aware, the same wherever the window starts", () => {
    expect(bucketMeans([1, 3, 5, 7], 2, 0, 2)).toEqual([2, 6]);
    expect(bucketMeans([null, null, 4, 6, 9], 2, 0, 3)).toEqual([null, 5, 9]);
    expect(bucketMeans([1, 3, 5, 7], 2, 1, 2)).toEqual([6]);
  });

  it("rolling mean, centred and null-aware", () => {
    expect(rolling([0, 3, 6, 9], 3)).toEqual([1.5, 3, 6, 7.5]);
    expect(rolling([0, null, 6, 9], 3)).toEqual([0, null, 7.5, 7.5]);
    expect(rolling([1, 2], 1)).toEqual([1, 2]);
    expect(rolling([2, 4], 30)).toEqual([3, 3]);
  });

  it("averages power longer outdoors when the chart is narrow", () => {
    expect([600, 3000, 5400].map((s) => smoothingS(s, 370, false))).toEqual([5, 15, 30]);
    expect(smoothingS(7200, 370, true)).toBe(90);
    expect(smoothingS(7200, 1500, true)).toBe(30);
    expect(smoothingS(600, 370, true)).toBe(5);
    expect(smoothingS(7200, 0, true)).toBe(30);
  });

  it("hasValues", () => {
    expect(hasValues([null, null])).toBe(false);
    expect(hasValues([null, 0])).toBe(true);
    expect(hasValues(null)).toBe(false);
  });

  it("shares and percentage labels", () => {
    expect(shares([30, 10, 60])).toEqual([30, 10, 60]);
    expect(shares([0, 0])).toEqual([0, 0]);
    expect(pctLabel(0.4)).toBe("<1 %");
    expect(pctLabel(0)).toBe("0 %");
    expect(pctLabel(74.6)).toBe("75 %");
  });
});

describe("dates", () => {
  it("formats days", () => {
    expect(shortDate("2026-11-17")).toBe("17 Nov");
    expect(longDate("2026-11-17")).toBe("Tue 17 Nov");
  });

  it("weekly ticks on Mondays for short ranges", () => {
    const days = Array.from({ length: 42 }, (_, i) => shiftDay("2026-10-11", i)); // Sun 11 Oct …
    const ticks = dateTicks(days, 10);
    expect(ticks.length).toBe(6);
    expect(ticks[0]).toEqual({ index: 1, label: "12 Oct" });
  });

  it("monthly ticks for long ranges, thinned to the maximum", () => {
    const days = Array.from({ length: 365 }, (_, i) => shiftDay("2025-11-22", i));
    const all = dateTicks(days, 20);
    expect(all.map((t) => t.label)).toEqual(["Dec", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov"]);
    expect(dateTicks(days, 4).length).toBeLessThanOrEqual(4);
  });
});

describe("durations", () => {
  it("effort labels", () => {
    expect(durationLabel(5)).toBe("5 s");
    expect(durationLabel(60)).toBe("1 min");
    expect(durationLabel(90)).toBe("1 min 30");
    expect(durationLabel(1200)).toBe("20 min");
    expect(durationLabel(3600)).toBe("1 h");
    expect(durationLabel(5400)).toBe("1 h 30");
  });

  it("hours labels", () => {
    expect(hoursLabel(0.75)).toBe("45 min");
    expect(hoursLabel(6)).toBe("6 h");
    expect(hoursLabel(6 + 1 / 3)).toBe("6 h 20");
  });

  it("curve ticks", () => {
    expect(curveTicks(1200)).toEqual([1, 5, 15, 60, 300, 1200]);
    expect(curveTickLabel(5)).toBe("5s");
    expect(curveTickLabel(1200)).toBe("20m");
    expect(curveTickLabel(3600)).toBe("1h");
  });

  it("picks the key bests in order, only those present", () => {
    const bests = [1, 5, 60, 300, 1200].map((d) => ({ durationS: d, watts: 1000 / d }));
    expect(pickBests(bests).map((b) => b.durationS)).toEqual([5, 60, 300, 1200]);
    expect(pickBests(null)).toEqual([]);
  });
});

describe("bands and numbers", () => {
  it("Seiler zones use the shared zone palette (D-31) and the contract's targets", () => {
    expect(SEILER.map((z) => z.color)).toEqual([ZONES[1].color, ZONES[2].color, ZONES[4].color]);
    expect(SEILER.map((z) => z.target)).toEqual([[75, 90], [0, 10], [10, 20]]);
    expect(vsRange(80, [75, 90])).toBe("in");
    expect(vsRange(60, [75, 90])).toBe("below");
    expect(vsRange(25, [10, 20])).toBe("above");
  });

  it("signed numbers use a real minus", () => {
    expect(signed(5)).toBe("+5");
    expect(signed(-12.4)).toBe("−12");
    expect(signed(0.2)).toBe("0");
    expect(signed(-1.25, 1)).toBe("−1.3");
  });
});

describe("goals and units", () => {
  it("converts km and miles both ways", () => {
    expect(kmIn(160.9344, "mi")).toBeCloseTo(100);
    expect(kmFrom(100, "mi")).toBeCloseTo(160.9344);
    expect(kmIn(150, "km")).toBe(150);
  });

  it("goal views in the user's unit, capped bars", () => {
    const d = goalView({ kind: "distance", target: 160.9344, done: 80.4672, pct: 50 }, "mi");
    expect(d).toMatchObject({ label: "Distance", done: "50", target: "100 mi", pct: 50, reached: false });
    const t = goalView({ kind: "time", target: 6, done: 6.5, pct: 108 }, "km");
    expect(t).toMatchObject({ done: "6 h 30", target: "6 h", pct: 100, reached: true });
    expect(goalView({ kind: "tss", target: 400, done: 123.4, pct: 30.85 }, "km")).toMatchObject({ done: "123", target: "400 TSS" });
  });
});

describe("projection", () => {
  const f = (date: string, ctl = 1) => ({ date, load: 0, ctl, atl: 0, tsb: 0 });
  it("appends the days after the last actual day", () => {
    const r = withProjection([f("2026-11-21"), f("2026-11-22")], [f("2026-11-22", 9), f("2026-11-23", 9), f("2026-11-24", 9)]);
    expect(r.actual).toBe(2);
    expect(r.series.map((x) => x.date)).toEqual(["2026-11-21", "2026-11-22", "2026-11-23", "2026-11-24"]);
    expect(r.series[1].ctl).toBe(1);
    expect(withProjection([f("2026-11-22")], []).series).toHaveLength(1);
    expect(withProjection([f("2026-11-22")], undefined).actual).toBe(1);
  });
});

describe("fitness window", () => {
  it("opens on six weeks, with the plan's days in the last quarter", () => {
    expect(homeWindow(100, 142)).toEqual({ end: 109, length: 42 });
    expect(homeWindow(100, 100)).toEqual({ end: 99, length: 42 });
    expect(homeWindow(5, 5)).toEqual({ end: 4, length: 5 });
  });
  it("pans within the series", () => {
    expect(panWindow({ end: 99, length: 42 }, -200, 100)).toEqual({ end: 41, length: 42 });
    expect(panWindow({ end: 50, length: 42 }, 100, 100)).toEqual({ end: 99, length: 42 });
    expect(panWindow({ end: 99, length: 42 }, -10.5, 100)).toEqual({ end: 88.5, length: 42 });
  });
  it("zooms around the day under the fingers", () => {
    const from = { end: 200, length: 40 };
    const day = (w: { end: number; length: number }, at: number) => w.end - (1 - at) * (w.length - 1);
    for (const at of [0, 0.3, 1]) {
      const w = zoomWindow(from, 2, at, 1000);
      expect(w.length).toBe(80);
      expect(Math.abs(day(w, at) - day(from, at))).toBeLessThan(1e-9);
    }
  });
  it("zooms between two weeks and everything", () => {
    expect(zoomWindow({ end: 99, length: 42 }, 0.01, 0.5, 100).length).toBe(14);
    expect(zoomWindow({ end: 7199, length: 7200 }, 0.001, 0, 7200, 120)).toEqual({ end: 119, length: 120 });
    expect(zoomWindow({ end: 60, length: 42 }, 50, 0.5, 100)).toEqual({ end: 99, length: 100 });
  });
  it("knows the whole days in view", () => {
    expect(daysIn({ end: 99, length: 42 })).toEqual([58, 99]);
    expect(daysIn({ end: 88.5, length: 42 })).toEqual([48, 88]);
  });
  it("keeps its ticks while it slides", () => {
    const all = Array.from({ length: 200 }, (_, i) => new Date(Date.UTC(2026, 0, 1 + i)).toISOString().slice(0, 10));
    const labels = (from: number, n: number) => dateTicks(all.slice(from, from + n), 4).map((t) => t.label);
    for (const n of [42, 100]) {
      const [a, b] = [labels(20, n), labels(23, n)];
      expect(a.filter((l) => b.includes(l)).length).toBeGreaterThanOrEqual(Math.min(a.length, b.length) - 1);
    }
  });
  it("dates a day of another year", () => {
    expect(datedLabel("2026-12-08", "2026-12-09")).toBe("Tue 8 Dec");
    expect(datedLabel("2021-12-08", "2026-12-09")).toBe("Wed 8 Dec 2021");
  });
  it("names its span", () => {
    expect(spanLabel("2021-03-04", "2021-06-20")).toBe("Mar 2021 – Jun 2021");
    expect(spanLabel("2021-06-01", "2021-06-20")).toBe("Jun 2021");
  });
  it("years label the ticks of a long history", () => {
    const long = Array.from({ length: 1500 }, (_, i) => shiftDay("2021-06-01", i));
    expect(dateTicks(long, 8).map((t) => t.label)).toEqual(["2022", "2023", "2024", "2025"]);
  });
});
