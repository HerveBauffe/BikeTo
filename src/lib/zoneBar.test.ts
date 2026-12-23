import { describe, expect, it } from "vitest";
import { bpmBounds, defaultModel, sameModel } from "./hrZones";
import {
  boundaryRange, changedBoundaries, clampBoundary, draftDiffers, hrDomain, setBoundary, valueToPct, xToValue,
} from "./zoneBar";

const A = { max: 213, resting: 46, lthr: 190 };
const M = defaultModel(); // bounds 146 163 180 196

describe("drag position to bpm", () => {
  const d = { lo: 100, hi: 200 };
  it("maps the track linearly and snaps to whole bpm", () => {
    expect(xToValue(0, 400, d)).toBe(100);
    expect(xToValue(400, 400, d)).toBe(200);
    expect(xToValue(101, 400, d)).toBe(125); // 100 + 0.2525 * 100 = 125.25
    expect(xToValue(103, 400, d)).toBe(126); // 125.75
  });
  it("stays on the track when the pointer leaves it", () => {
    expect(xToValue(-50, 400, d)).toBe(100);
    expect(xToValue(900, 400, d)).toBe(200);
    expect(xToValue(10, 0, d)).toBe(100);
  });
  it("positions the other way round", () => {
    expect(valueToPct(150, d)).toBe(50);
    expect(valueToPct(50, d)).toBe(0);
    expect(valueToPct(250, d)).toBe(100);
  });
  it("the HR domain spans Z1's start to max HR", () => {
    expect(hrDomain(M, A)).toEqual({ lo: 130, hi: 213 });
  });
});

describe("no crossing", () => {
  it("a boundary stays 1 bpm from its neighbours", () => {
    expect(boundaryRange(M, 1, A)).toEqual([147, 179]);
    expect(clampBoundary(150, 147, 179)).toBe(150);
    expect(clampBoundary(100, 147, 179)).toBe(147);
    expect(clampBoundary(300, 147, 179)).toBe(179);
  });
  it("dragging past a neighbour stops next to it", () => {
    expect(bpmBounds(setBoundary(M, 1, 190, A), A)).toEqual([146, 179, 180, 196]);
    expect(bpmBounds(setBoundary(M, 2, 100, A), A)).toEqual([146, 163, 164, 196]);
  });
  it("the outer boundaries respect 20 % and 125 % of the base", () => {
    expect(boundaryRange(M, 0, A)[0]).toBe(Math.ceil(46 + 0.2 * 167));
    expect(boundaryRange(M, 3, A)[1]).toBe(Math.floor(46 + 1.25 * 167));
  });
});

describe("bpm to stored fraction", () => {
  it("stores the dragged bpm as a fraction of the reserve and reads back the same bpm", () => {
    const m = setBoundary(M, 1, 170, A);
    expect(m.limits[1]).toBeCloseTo((170 - 46) / 167, 3);
    expect(bpmBounds(m, A)[1]).toBe(170);
    expect(m.limits[0]).toBe(0.6);
    expect(m.limits[2]).toBe(0.8);
  });
  it("uses the base of the method", () => {
    const mx = setBoundary(defaultModel("maxHr"), 0, 130, A);
    expect(mx.limits[0]).toBeCloseTo(130 / 213, 3);
    const lt = setBoundary(defaultModel("lthr"), 0, 152, A);
    expect(lt.limits[0]).toBeCloseTo(152 / 190, 3);
  });
  it("every whole bpm round-trips", () => {
    for (let v = 147; v <= 179; v++) expect(bpmBounds(setBoundary(M, 1, v, A), A)[1]).toBe(v);
  });
  it("dragging onto the same bpm changes nothing, and back onto the stored one restores it", () => {
    expect(sameModel(setBoundary(M, 1, 163, A), M)).toBe(true);
    const away = setBoundary(M, 1, 170, A, M);
    expect(sameModel(away, M)).toBe(false);
    expect(sameModel(setBoundary(away, 1, 163, A, M), M)).toBe(true);
  });
});

describe("draft against stored", () => {
  it("no draft or an identical one is no change", () => {
    expect(draftDiffers(M, null)).toBe(false);
    expect(draftDiffers(M, defaultModel())).toBe(false);
  });
  it("a moved boundary or another method is a change", () => {
    expect(draftDiffers(M, setBoundary(M, 0, 150, A))).toBe(true);
    expect(draftDiffers(M, defaultModel("maxHr"))).toBe(true);
  });
  it("lists the boundaries that moved", () => {
    expect(changedBoundaries(M, setBoundary(M, 2, 175, A), A)).toEqual([2]);
    expect(changedBoundaries(M, M, A)).toEqual([]);
    expect(changedBoundaries(M, defaultModel("lthr"), A)).toEqual([0, 1, 2, 3]);
  });
});
