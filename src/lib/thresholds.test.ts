import { describe, expect, it } from "vitest";
import {
  METRICS, applyThresholdRanges, biggest, currentEntry, entriesOf, fieldProblem, reanalysisText, requestCounter, sourceLabel, validEntry,
  type Threshold,
} from "./thresholds";

const e = (id: string, metric: Threshold["metric"], value: number, from: string, extra: Partial<Threshold> = {}): Threshold => ({
  id, updatedAt: 1, deleted: false, metric, value, from, source: "manual", ...extra,
});

describe("history list", () => {
  const all = [e("a", "ftp", 250, "2026-01-01"), e("b", "ftp", 290, "2026-10-01"), e("c", "maxHr", 190, "2026-01-01"), e("d", "ftp", 270, "2026-05-01", { deleted: true })];
  it("lists one metric newest first, without deleted entries", () => {
    expect(entriesOf(all, "ftp").map((x) => x.id)).toEqual(["b", "a"]);
    expect(entriesOf(all, "lthr")).toEqual([]);
  });
  it("tags the entry Rust marked current, never one of its own guess", () => {
    const marked = [e("a", "ftp", 250, "2026-01-01"), e("b", "ftp", 290, "2026-10-01", { current: true }), e("f", "ftp", 300, "2027-01-01")];
    expect(currentEntry(marked, "ftp")?.id).toBe("b");
    expect(currentEntry(all, "ftp")).toBeNull();
    expect(currentEntry(marked, "maxHr")).toBeNull();
  });
  it("labels sources", () => {
    expect([sourceLabel("manual"), sourceLabel("garmin"), sourceLabel("ftpTest")]).toEqual(["Manual", "From Garmin", "FTP test"]);
  });
});

describe("ranges and field checks", () => {
  it("takes Rust's range table", () => {
    applyThresholdRanges({ maxHr: [100, 230] });
    expect(METRICS.maxHr).toMatchObject({ min: 100, max: 230 });
    expect(fieldProblem("maxHr", 240)).not.toBeNull();
    applyThresholdRanges({ maxHr: [100, 250] });
    expect(fieldProblem("maxHr", 240)).toBeNull();
    applyThresholdRanges(null);
  });
  it("accepts only complete in-range values", () => {
    expect(fieldProblem("ftp", 290)).toBeNull();
    expect(fieldProblem("ftp", 29)).toMatch(/50–600 W/);
    expect(fieldProblem("maxHr", 1)).not.toBeNull();
    expect(fieldProblem("lthr", null)).not.toBeNull();
    expect(fieldProblem("ftp", Number.NaN)).not.toBeNull();
  });
  it("keeps LTHR below max HR", () => {
    expect(fieldProblem("lthr", 170, 190)).toBeNull();
    expect(fieldProblem("lthr", 190, 190)).toMatch(/below max/);
    expect(fieldProblem("lthr", 170, null)).toBeNull();
  });
});

describe("request counter and previews", () => {
  it("drops a response that is not from the latest request", () => {
    const c = requestCounter();
    const first = c.next();
    const second = c.next();
    expect(c.isLatest(first)).toBe(false);
    expect(c.isLatest(second)).toBe(true);
  });
  it("shows the preview that re-analyses the most", () => {
    expect(biggest([])).toBeNull();
    expect(biggest([{ count: 0, since: null }])).toBeNull();
    expect(biggest([{ count: 3, since: "2026-10-01" }, { count: 12, since: "2026-09-01" }])?.count).toBe(12);
  });
});

describe("reanalysisText", () => {
  it("says how many and since when", () => {
    expect(reanalysisText({ count: 12, since: "2026-10-01" }, 2026)).toBe("Re-analyses 12 activities since 1 Oct");
    expect(reanalysisText({ count: 1, since: "2025-10-01" }, 2026)).toBe("Re-analyses 1 activity since 1 Oct 2025");
  });
  it("is empty when nothing is touched", () => {
    expect(reanalysisText({ count: 0, since: null })).toBe("");
  });
});

describe("validEntry (edit form)", () => {
  it("accepts a complete in-range value and a date", () => {
    expect(validEntry("ftp", 290, "2026-10-01")).toEqual({ value: 290, from: "2026-10-01" });
  });
  it("rejects partial, out-of-range and empty values or a missing date", () => {
    expect(validEntry("ftp", 29, "2026-10-01")).toBeNull();
    expect(validEntry("ftp", null, "2026-10-01")).toBeNull();
    expect(validEntry("maxHr", 300, "2026-10-01")).toBeNull();
    expect(validEntry("ftp", 290, "")).toBeNull();
  });
  it("refuses a date after today", () => {
    expect(validEntry("ftp", 290, "2026-11-24", "2026-11-23")).toBeNull();
    expect(validEntry("ftp", 290, "2026-11-23", "2026-11-23")).not.toBeNull();
  });
});
