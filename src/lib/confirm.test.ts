import { describe, expect, it } from "vitest";
import { createConfirm } from "./confirm";

describe("createConfirm", () => {
  const make = () => {
    let t = 0;
    const c = createConfirm<string>(1500, () => t);
    return { c, at: (ms: number) => (t = ms) };
  };

  it("first press arms, second executes and disarms", () => {
    const { c, at } = make();
    expect(c.press("a")).toBe(false);
    expect(c.armed()).toBe("a");
    at(1000);
    expect(c.press("a")).toBe(true);
    expect(c.armed()).toBeNull();
    expect(c.press("a")).toBe(false);
  });

  it("times out", () => {
    const { c, at } = make();
    c.press("a");
    at(1600);
    expect(c.armed()).toBeNull();
    expect(c.press("a")).toBe(false);
    expect(c.armed()).toBe("a");
  });

  it("another key re-arms instead of confirming", () => {
    const { c } = make();
    c.press("a");
    expect(c.press("b")).toBe(false);
    expect(c.armed()).toBe("b");
    expect(c.press("a")).toBe(false);
  });

  it("disarm cancels", () => {
    const { c } = make();
    c.press("a");
    c.disarm();
    expect(c.armed()).toBeNull();
    expect(c.press("a")).toBe(false);
  });
});
