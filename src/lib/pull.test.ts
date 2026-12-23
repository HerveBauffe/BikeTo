import { expect, it } from "vitest";
import { pullCloses } from "./pull";

it("a long pull or a quick flick down closes the sheet", () => {
  expect(pullCloses(120, 900)).toBe(true);
  expect(pullCloses(40, 60)).toBe(true);
  expect(pullCloses(40, 600)).toBe(false);
  expect(pullCloses(10, 5)).toBe(false);
  expect(pullCloses(-200, 100)).toBe(false);
});
