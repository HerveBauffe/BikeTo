import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { FIGURES, drawFigure, poseAt, solve } from "./figures";

const library = readFileSync("crates/velo-core/src/strength/library.rs", "utf8");
const exercises = [...new Set([...library.matchAll(/"([A-Z][A-Z_]*\/[A-Z0-9_]+)"/g)].map((m) => m[1]).filter((n) => n !== "CATEGORY/NAME"))];

it("has a figure for every exercise, and no other", () => {
  expect(exercises.length).toBeGreaterThan(50);
  expect(Object.keys(FIGURES).sort()).toEqual([...exercises].sort());
});

describe.each(Object.entries(FIGURES))("%s", (_, f) => {
  const end = f.k[f.k.length - 1][0];
  const times = Array.from({ length: 41 }, (_, i) => (i / 40) * (end - 1));

  it("stretches no limb and goes through no floor", () => {
    for (const ms of times) {
      const b = solve(f, poseAt(f, ms));
      const limbs = f.legs === false ? b.arms : [...b.legs, ...b.arms];
      for (const l of limbs) {
        const d = Math.hypot(l.to[0] - l.from[0], l.to[1] - l.from[1]);
        expect(d, `reach at ${Math.round(ms)} ms: ${JSON.stringify(l)}`).toBeLessThanOrEqual(l.reach + 0.6);
        for (const j of [l.mid, l.to]) expect(j[1], `floor at ${Math.round(ms)} ms: ${JSON.stringify(l)}`).toBeLessThanOrEqual(f.g - 1.5);
      }
      expect(Math.max(b.head[1] + 4, ...b.toes.map((t) => t[1])), `head and toes at ${Math.round(ms)} ms`).toBeLessThanOrEqual(f.g + 1);
    }
  });

  it("loops in order and draws", () => {
    expect(f.k.every(([t], i) => !i || t > f.k[i - 1][0])).toBe(true);
    expect(drawFigure(f, end / 3)).not.toContain("NaN");
  });
});
