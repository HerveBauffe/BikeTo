import { describe, expect, it } from "vitest";
import { aerobicSays } from "./aerobic";
import type { Aerobic } from "./analytics";
import { blockSpan, justEnded, nextText, type BlockReview } from "./blocks";
import { periods } from "./curvePeriods";

const block: BlockReview = {
  start: "2026-11-23", end: "2026-12-20", phase: "base", headline: "", weeks: [], fitness: { before: 46, after: 54 }, aerobic: null, bests: [],
  next: [{ phase: "base", start: "2026-12-21", weeks: 2 }, { phase: "build", start: "2027-01-04", weeks: 1 }],
};

describe("aerobic progress", () => {
  const a = (before: [string, number] | null, nowW = 191.4): Aerobic => ({ bpm: 150, points: [], indoors: true, nowW, before });
  it("says the change, and nothing under a few watts", () => {
    expect(aerobicSays(a(["2025-12-26", 165]), "2026-12-25")).toBe("26 W more than a year ago, for the same heart rate.");
    expect(aerobicSays(a(["2026-06-12", 200]), "2026-12-25")).toBe("9 W less than on 12 Jun, for the same heart rate.");
    expect(aerobicSays(a(["2026-06-12", 189]), "2026-12-25")).toBe("About the same as on 12 Jun.");
    expect(aerobicSays(a(null), "2026-12-25")).toBe("The comparison comes with more steady rides.");
  });
});

describe("blocks", () => {
  it("shows on Today for a week after its end", () => {
    expect(["2026-12-20", "2026-12-21", "2026-12-27", "2026-12-28"].map((d) => !!justEnded([block], d))).toEqual([false, true, true, false]);
    expect(justEnded([], "2026-12-21")).toBeNull();
  });
  it("says its dates and what follows", () => {
    expect(blockSpan(block)).toBe("23 Nov to 20 Dec");
    expect(nextText(block.next)).toBe("Base for 2 weeks, then Build from 4 Jan.");
    expect(nextText(block.next.slice(1))).toBe("Build for 1 week.");
    expect(nextText([])).toBeNull();
  });
});

describe("power curve periods", () => {
  it("lists them with their dates", () => {
    const p = periods("2026-12-25", [2026, 2025], [block]);
    expect(p.map((x) => x.label)).toEqual(["All time", "Last 90 days", "90 days, a year ago", "Last 12 months", "2026", "2025", "Base block, 23 Nov to 20 Dec"]);
    expect(p[1]).toMatchObject({ from: "2026-09-27", to: null });
    expect(p[2]).toMatchObject({ from: "2025-09-28", to: "2025-12-26" });
    expect(p[5]).toMatchObject({ from: "2025-01-01", to: "2025-12-31" });
  });
});
