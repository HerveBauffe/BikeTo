import { describe, expect, it } from "vitest";
import { groupEstimate } from "./groupRide";

describe("groupEstimate", () => {
  it("matches the Rust load estimate", () => {
    expect(groupEstimate(120, "steady")).toBe(98);
    expect(groupEstimate(90, "easy")).toBe(54);
    expect(groupEstimate(60, "hard")).toBe(64);
  });
});
