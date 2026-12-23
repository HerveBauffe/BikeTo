import { describe, expect, it } from "vitest";
import { commitNumber, reconcileRider } from "./rider";

const DEF = { ftpW: 200, weightKg: 75 };

describe("reconcileRider", () => {
  it("the database wins", () => {
    expect(reconcileRider({ ftpW: 250, weightKg: 70 }, { ftpW: 180, weightKg: 80 }, DEF)).toEqual({
      apply: { ftpW: 250, weightKg: 70 },
      push: null,
    });
  });
  it("migrates legacy localStorage values once", () => {
    expect(reconcileRider(null, { ftpW: 180, weightKg: 80 }, DEF)).toEqual({ apply: null, push: { ftpW: 180, weightKg: 80 } });
  });
  it("falls back to defaults for missing or bad values", () => {
    expect(reconcileRider(null, null, DEF)).toEqual({ apply: null, push: DEF });
    expect(reconcileRider(null, { ftpW: -1 }, DEF)).toEqual({ apply: null, push: DEF });
    expect(reconcileRider({ ftpW: 0, weightKg: 70 }, { ftpW: 190 }, DEF)).toEqual({ apply: null, push: { ftpW: 190, weightKg: 75 } });
  });
});

describe("commitNumber", () => {
  it("a partial entry keeps the stored FTP", () => {
    expect(commitNumber(2, 290, 50, 600)).toBe(290);
    expect(commitNumber(29, 290, 50, 600)).toBe(290);
    expect(commitNumber(null, 290, 50, 600)).toBe(290);
    expect(commitNumber(Number.NaN, 290, 50, 600)).toBe(290);
    expect(commitNumber(900, 290, 50, 600)).toBe(290);
  });
  it("a complete value commits", () => {
    expect(commitNumber(290, 250, 50, 600)).toBe(290);
    expect(commitNumber(50, 250, 50, 600)).toBe(50);
  });
});
