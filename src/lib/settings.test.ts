import { describe, expect, it } from "vitest";
import {
  ACTIONS, BUTTONS, DEFAULT_PREFERENCES, cycleAction, defaultTable, distance, isDefaultTable,
  missingRequired, powerZones, pendingCount, changedButtons, remapProblem, resolveBindings, speed, toStored, withBinding, wPerKg,
} from "./settings";
import { ZONES } from "./chart";
import { DEFAULT_BUTTON_BINDINGS, RIDE_COMMANDS, intensityStep, setIntensityStep, _resetLayers } from "./input";

describe("zones", () => {
  it("power zones from FTP use the shared table and the chart colours", () => {
    const z = powerZones(200);
    expect(z.map((x) => [x.name, x.lo, x.hi])).toEqual([
      ["Z1", 0, 110], ["Z2", 111, 150], ["Z3", 151, 180], ["Z4", 181, 210], ["Z5", 211, 240], ["Z6", 241, null],
    ]);
    expect(z.map((x) => [x.loPct, x.hiPct])).toEqual([[0, 55], [55, 75], [75, 90], [90, 105], [105, 120], [120, null]]);
    expect(z.map((x) => x.color)).toEqual(ZONES.map((x) => x.color));
    expect(z[4].label).toBe("VO2max");
    expect(z[5].label).toBe("Anaerobic");
  });

  it("uses the limits sent by Rust", () => {
    expect(powerZones(100, [0.5, 0.7, 0.9, 1.1, 1.3])[1]).toMatchObject({ lo: 51, hi: 70 });
  });

  it("W/kg", () => {
    expect(wPerKg(250, 70)).toBe("3.57");
    expect(wPerKg(250, 0)).toBe("—");
  });
});

describe("units", () => {
  it("converts distance and speed", () => {
    expect(distance(16093.44, "mi")).toBe("10.0");
    expect(distance(12345, "km")).toBe("12.3");
    expect(distance(null, "km")).toBe("—");
    expect(speed(32.18688, "mi")).toBe("20.0");
    expect(speed(30, "km", 0)).toBe("30");
    expect(speed(Number.NaN, "mi")).toBe("—");
  });
});

describe("button remap", () => {
  it("lists every controller button once, and the default actions are offered", () => {
    expect(new Set(BUTTONS.map((b) => b.button)).size).toBe(12);
    const offered = ACTIONS.map((a) => a.action);
    for (const a of Object.values(DEFAULT_BUTTON_BINDINGS)) expect(offered).toContain(a);
  });

  it("cycles through the actions, wrapping, including Nothing", () => {
    expect(cycleAction("playPause", 1)).toBe("menu");
    expect(cycleAction("playPause", -1)).toBeNull();
    expect(cycleAction(null, 1)).toBe("playPause");
    expect(cycleAction(undefined, -1)).toBe("shiftDown");
  });

  it("binds, unbinds and guards the required action", () => {
    const t = withBinding(DEFAULT_BUTTON_BINDINGS, "z", "menu");
    expect(t.z).toBe("menu");
    expect(DEFAULT_BUTTON_BINDINGS.z).toBe("seekBack"); // defaults untouched
    expect(withBinding(t, "z", null).z).toBeUndefined();
    expect(missingRequired(withBinding(DEFAULT_BUTTON_BINDINGS, "b", null))).toEqual(["menu"]);
    expect(missingRequired(withBinding(t, "b", null))).toEqual([]);
  });

  it("stores only what differs, and reset gives the defaults", () => {
    let table = defaultTable();
    expect(toStored(table)).toEqual({});
    table = withBinding(table, "y", "intensityUp");
    const stored = toStored(table);
    expect(Object.keys(stored)).toEqual(["ride"]);
    expect(resolveBindings(stored)).toEqual(table);
    expect(isDefaultTable(resolveBindings(null))).toBe(true);
    expect(resolveBindings({})).toEqual(defaultTable());
  });

  it("drops unknown entries, refuses a table without the ride menu, ignores an old nav table", () => {
    expect(resolveBindings({ ride: { a: "menu", x: "menu", b: "fly", y: "select" } })).toEqual({ a: "menu" });
    expect(resolveBindings({ ride: { a: "playPause" } })).toEqual(DEFAULT_BUTTON_BINDINGS);
    const old = { nav: { a: "select" }, ride: { a: "menu", b: "playPause" } } as unknown as Parameters<typeof resolveBindings>[0];
    expect(resolveBindings(old)).toEqual({ a: "menu", b: "playPause" });
  });
});

describe("intensity step", () => {
  it("defaults to 5 % and updates the ride commands", () => {
    expect(DEFAULT_PREFERENCES.intensityStepPct).toBe(5);
    expect(intensityStep()).toBe(5);
    setIntensityStep(3);
    expect(RIDE_COMMANDS.intensityUp).toEqual({ adjustIntensity: 3 });
    expect(RIDE_COMMANDS.intensityDown).toEqual({ adjustIntensity: -3 });
    setIntensityStep(40);
    expect(intensityStep()).toBe(10);
    _resetLayers();
    expect(RIDE_COMMANDS.intensityUp).toEqual({ adjustIntensity: 5 });
  });
});

describe("batch button remap", () => {
  it("counts pending changes", () => {
    const saved = defaultTable();
    let draft = defaultTable();
    expect(pendingCount(saved, draft)).toBe(0);
    draft = withBinding(draft, "y", "playPause");
    expect(changedButtons(saved, draft)).toEqual(["y"]);
    expect(pendingCount(saved, draft)).toBe(1);
  });

  it("accepts the defaults and several valid changes at once", () => {
    expect(remapProblem(defaultTable())).toBeNull();
    // swap two buttons: each step alone could be refused, together they are fine
    const t = withBinding(withBinding(defaultTable(), "b", "playPause"), "a", "menu");
    expect(remapProblem(t)).toBeNull();
  });

  it("refuses a remap without the ride menu", () => {
    const msg = remapProblem(withBinding(defaultTable(), "b", null))!;
    expect(msg).toContain("during a ride");
    expect(msg).toContain("“Ride menu”");
  });
});
