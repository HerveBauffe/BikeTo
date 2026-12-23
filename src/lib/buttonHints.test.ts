import { describe, expect, it } from "vitest";
import { buttonsFor, glyphFor } from "./buttonHints";
import { DEFAULT_BUTTON_BINDINGS } from "./input";

describe("buttonsFor", () => {
  it("finds the default buttons", () => {
    expect(buttonsFor(DEFAULT_BUTTON_BINDINGS, "skipForward")).toEqual(["right"]);
    expect(buttonsFor(DEFAULT_BUTTON_BINDINGS, "playPause")).toEqual(["a"]);
    expect(buttonsFor(DEFAULT_BUTTON_BINDINGS, "menu")).toEqual(["b"]);
    expect(buttonsFor(DEFAULT_BUTTON_BINDINGS, "seekBack")).toEqual(["z"]);
  });
  it("follows a remap and lists every button of an action", () => {
    const t = { ...DEFAULT_BUTTON_BINDINGS, onOff: "playPause" as const, a: "menu" as const };
    expect(buttonsFor(t, "playPause")).toEqual(["onOff"]);
    expect(buttonsFor(t, "menu")).toEqual(["a", "b"]);
  });
  it("returns nothing for an unbound action", () => {
    expect(buttonsFor({}, "menu")).toEqual([]);
  });
  it("has a glyph for every button", () => {
    expect(glyphFor("shiftUp").kind).toBe("shifter");
    expect(glyphFor("left").text).toBe("◀");
  });
});
