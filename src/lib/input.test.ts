import { afterEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_BUTTON_BINDINGS, RIDE_COMMANDS, _resetLayers, buttonAction,
  dispatch, dispatchButton, dispatchKey, keyAction, pushLayer, setBindings, type Action,
} from "./input";
import type { Button } from "./devices";

afterEach(_resetLayers);

const key = (k: string, mods = {}) =>
  ({ key: k, target: null, preventDefault: vi.fn(), ctrlKey: false, altKey: false, metaKey: false, ...mods }) as unknown as KeyboardEvent;

describe("bindings", () => {
  it("maps the Ride buttons to ride actions", () => {
    expect(buttonAction("a")).toBe("playPause");
    expect(buttonAction("b")).toBe("menu");
    expect(buttonAction("right")).toBe("skipForward");
    expect(buttonAction("left")).toBe("skipBack");
    expect(buttonAction("shiftUp")).toBe("shiftUp");
    expect(buttonAction("y")).toBe("seekForward");
    expect(buttonAction("onOff")).toBeNull();
  });

  it("every ride binding except menu has an engine command", () => {
    for (const a of Object.values(DEFAULT_BUTTON_BINDINGS) as Action[]) {
      if (a !== "menu") expect(RIDE_COMMANDS[a], a).toBeDefined();
    }
    expect(RIDE_COMMANDS.playPause).toBe("togglePause");
    expect(RIDE_COMMANDS.intensityUp).toEqual({ adjustIntensity: 5 });
    expect(RIDE_COMMANDS.seekBack).toEqual({ seekBy: -60 });
  });

  it("keys", () => {
    expect(keyAction(" ")).toBe("playPause");
    expect(keyAction("Escape")).toBe("menu");
    expect(keyAction("x")).toBeNull();
  });

  it("can be remapped", () => {
    setBindings({ z: "playPause" }, {});
    expect(buttonAction("z")).toBe("playPause");
    expect(buttonAction("a")).toBeNull();
  });
});

describe("layers", () => {
  it("ignores buttons and keys while no layer is active (outside the ride)", () => {
    expect(dispatchButton("a" as Button)).toBe(false);
    const e = key("ArrowDown");
    expect(dispatchKey(e)).toBe(false);
    expect(e.preventDefault).not.toHaveBeenCalled();
  });

  it("the top layer sees actions first, unhandled ones fall through", () => {
    const base: Action[] = [];
    const ride: Action[] = [];
    pushLayer({ handle: (a) => (base.push(a), true) });
    const remove = pushLayer({ handle: (a) => (a === "playPause" ? (ride.push(a), true) : false) });
    dispatchButton("a" as Button);
    dispatchButton("up" as Button);
    expect(ride).toEqual(["playPause"]);
    expect(base).toEqual(["intensityUp"]);
    remove();
    dispatchButton("a");
    expect(base).toEqual(["intensityUp", "playPause"]);
  });

  it("returns false when nobody consumes", () => {
    pushLayer({ handle: () => false });
    expect(dispatch("menu")).toBe(false);
  });

  it("fixed hooks (the ride menu) see raw input before the bindings", () => {
    const seen: string[] = [];
    pushLayer({
      handle: (a) => (seen.push(a), true),
      button: (b) => (b === "a" ? (seen.push("menu-select"), true) : false),
      key: (e) => (e.key === "Escape" ? (seen.push("menu-close"), true) : false),
    });
    dispatchButton("a");
    dispatchButton("b");
    const esc = key("Escape");
    expect(dispatchKey(esc)).toBe(true);
    expect(esc.preventDefault).toHaveBeenCalled();
    expect(seen).toEqual(["menu-select", "menu", "menu-close"]);
  });

  it("keyboard: prevents default when consumed, ignores modified keys", () => {
    const seen: Action[] = [];
    pushLayer({ handle: (a) => (seen.push(a), true) });
    const e = key("ArrowDown");
    expect(dispatchKey(e)).toBe(true);
    expect(e.preventDefault).toHaveBeenCalled();
    expect(dispatchKey(key("r", { ctrlKey: true }))).toBe(false);
    expect(seen).toEqual(["intensityDown"]);
  });
});
