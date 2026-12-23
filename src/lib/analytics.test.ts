import { describe, expect, it } from "vitest";
import { yearDay, activityLoad, dayOf, importSummary, shiftDay, tzOffsetMin, type ImportReport, type RideAnalysis } from "./analytics";

const analysis = (hrTss: number | null): RideAnalysis => ({ version: 1, hrTss, powerBests: [], zoneS: null, seilerS: null, hrSource: false });

describe("days", () => {
  it("tzOffsetMin is minutes east of UTC", () => {
    const d = new Date();
    expect(tzOffsetMin(d)).toBe(-d.getTimezoneOffset());
  });

  it("local day of an instant with an offset", () => {
    const t = Date.UTC(2026, 10, 21, 23, 30); // 23:30 UTC
    expect(dayOf(t, 0)).toBe("2026-11-21");
    expect(dayOf(t, 60)).toBe("2026-11-22"); // Paris
    expect(dayOf(Date.UTC(2026, 10, 21, 2, 0), -300)).toBe("2026-11-20"); // New York
  });

  it("shifts across months and leap days", () => {
    expect(shiftDay("2026-11-30", 1)).toBe("2026-12-01");
    expect(shiftDay("2028-03-01", -1)).toBe("2028-02-29");
    expect(shiftDay("2026-01-05", -6)).toBe("2025-12-30");
  });
});

describe("activityLoad", () => {
  it("TSS first, then hrTSS, else null", () => {
    expect(activityLoad({ tss: 55, analysis: analysis(70) })).toEqual({ value: 55, source: "tss" });
    expect(activityLoad({ tss: null, analysis: analysis(70) })).toEqual({ value: 70, source: "hrTss" });
    expect(activityLoad({ tss: null, analysis: analysis(null) })).toBeNull();
    expect(activityLoad({ tss: null })).toBeNull();
    expect(activityLoad({ tss: -1, analysis: null })).toBeNull();
  });
});

describe("importSummary", () => {
  it("counts", () => {
    const r: ImportReport = { imported: [], duplicates: ["a.fit", "b.fit"], failed: [{ file: "c.fit", error: "x" }] };
    expect(importSummary(r)).toBe("0 imported, 2 duplicates, 1 failed");
    expect(importSummary({ imported: [], duplicates: ["a"], failed: [] })).toBe("0 imported, 1 duplicate");
  });
});

describe("yearDay", () => {
  it("counts from 1 January, leap years included", () => {
    expect(yearDay("2026-01-01")).toBe(1);
    expect(yearDay("2026-12-31")).toBe(365);
    expect(yearDay("2024-03-01")).toBe(61);
    expect(yearDay("2024-12-31")).toBe(366);
  });
});
