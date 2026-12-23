// Guards D-29: the TypeScript copy of the power-zone table (chart.ts) matches the one Rust
// owns (crates/velo-core/src/zones.rs), which Rust also sends at runtime.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { SWEET_SPOT, ZONES, applyZoneTable, zoneLimits } from "./chart";

const rust = readFileSync(resolve(__dirname, "../../crates/velo-core/src/zones.rs"), "utf8");
// The right-hand side of a `pub const` in zones.rs, as a list of its items.
const rustConst = (pattern: RegExp) => {
  const m = rust.match(pattern);
  expect(m, String(pattern)).not.toBeNull();
  return m![1].split(",").map((x) => x.trim().replace(/"/g, "")).filter(Boolean);
};

describe("power-zone table matches velo-core", () => {
  it("limits", () => {
    expect(zoneLimits()).toEqual(rustConst(/pub const ZONE_LIMITS: \[f64; 5\] = \[([^\]]+)\];/).map(Number));
    expect(ZONES[ZONES.length - 1].max).toBe(Infinity);
  });

  it("names", () => {
    expect(ZONES.map((z) => z.label)).toEqual(rustConst(/pub const ZONE_NAMES: \[&str; ZONE_COUNT\] = \[([^\]]+)\];/));
  });

  it("sweet spot", () => {
    expect(SWEET_SPOT).toEqual(rustConst(/pub const SWEET_SPOT: \(f64, f64\) = \(([^)]+)\);/).map(Number));
  });

  it("ignores a malformed table from Rust", () => {
    expect(applyZoneTable(null)).toBe(false);
    expect(applyZoneTable({ limits: [0.5], names: [], sweetSpot: [0.8, 0.9] })).toBe(false);
    expect(zoneLimits()).toEqual([0.55, 0.75, 0.9, 1.05, 1.2]);
  });
});
