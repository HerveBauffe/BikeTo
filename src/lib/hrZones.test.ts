import { describe, expect, it } from "vitest";
import {
  anchors, bpmBounds, defaultModel, fractionAt, hrZoneRows, isDefaultModel, limitsProblem, sameModel,
} from "./hrZones";

const A = { max: 213, resting: 46, lthr: 190 };

describe("bounds (same numbers as hr_zones.rs)", () => {
  it("%HRR: Z2 upper = 46 + 0.70 · 167 = 163", () => {
    expect(bpmBounds(defaultModel(), A)).toEqual([146, 163, 180, 196]);
  });
  it("% max HR and % LTHR", () => {
    expect(bpmBounds(defaultModel("maxHr"), A)).toEqual([128, 149, 170, 192]);
    expect(bpmBounds(defaultModel("lthr"), A)).toEqual([154, 169, 177, 188]);
  });
});

describe("anchors", () => {
  it("fills the gaps like HrProfile::resolve", () => {
    expect(anchors(190, null, null, null, 2026)).toEqual({ max: 190, resting: 60, lthr: 171 });
    expect(anchors(null, 50, null, 1986, 2026)?.max).toBeCloseTo(180);
    expect(anchors(null, null, null, null, 2026)).toBeNull();
    expect(anchors(190, 190, null, null, 2026)).toBeNull();
  });
});

describe("zone editor", () => {
  const m = defaultModel();
  it("% ↔ bpm", () => {
    expect(fractionAt(m, 163, A)).toBeCloseTo(0.7, 2);
  });
  it("validates limits like Rust", () => {
    expect(limitsProblem([0.6, 0.7, 0.8, 0.9])).toBeNull();
    expect(limitsProblem([0.6, 0.6, 0.8, 0.9])).not.toBeNull();
    expect(limitsProblem([0.1, 0.6, 0.8, 0.9])).not.toBeNull();
    expect(limitsProblem([0.2, 0.6, 0.8, 1.25])).toBeNull(); // 20 % and 125 % are inside, as in Rust
    expect(limitsProblem([0.6, 0.7, 0.8, 1.26])).not.toBeNull();
  });
  it("reset: only the %HRR defaults count as default", () => {
    expect(isDefaultModel(defaultModel())).toBe(true);
    expect(isDefaultModel({ ...m, limits: [0.6, 0.75, 0.8, 0.9] })).toBe(false);
    expect(isDefaultModel(defaultModel("maxHr"))).toBe(false);
  });
  it("rows show the ranges", () => {
    const rows = hrZoneRows(m, A);
    expect(rows.map((r) => [r.lo, r.hi])).toEqual([[130, 146], [147, 163], [164, 180], [181, 196], [197, null]]);
    expect(rows.map((r) => r.hiPct)).toEqual([60, 70, 80, 90, null]);
    expect(hrZoneRows(m, null)[0].lo).toBeNull();
  });
});

describe("sameModel", () => {
  it("tells a draft from the stored model", () => {
    expect(sameModel(defaultModel(), defaultModel())).toBe(true);
    expect(sameModel(defaultModel(), defaultModel("maxHr"))).toBe(false);
    expect(sameModel(defaultModel(), { method: "hrr", limits: [0.6, 0.7, 0.8, 0.91] })).toBe(false);
  });
});
