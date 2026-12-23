import { expect, it } from "vitest";
import { cogPath, wavyArc } from "./cog";

it("draws a closed scalloped circle that stays between its two radii", () => {
  const p = cogPath(50, 50, 40, 2, 10);
  expect(p.startsWith("M50.0 8.0L")).toBe(true); // a crest at the top
  expect(p.endsWith("Z")).toBe(true);
  const radii = p.slice(1, -1).split("L").map((xy) => { const [x, y] = xy.split(" ").map(Number); return Math.hypot(x - 50, y - 50); });
  expect(Math.max(...radii)).toBeLessThan(42.1);
  expect(Math.min(...radii)).toBeGreaterThan(37.9);
});

it("draws a wavy arc over part of the turn", () => {
  const p = wavyArc(50, 50, 40, 0, 1, 0, 0.25);
  expect(p.startsWith("M50.0 10.0L")).toBe(true);
  expect(p.endsWith("L90.0 50.0")).toBe(true);
});
