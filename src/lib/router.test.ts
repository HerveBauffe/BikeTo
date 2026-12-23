import { beforeEach, describe, expect, it } from "vitest";
import { back, backTo, go, reset, router, setLeaveGuard } from "./stores/router.svelte";

describe("router leave guard", () => {
  beforeEach(() => reset("home"));

  it("blocks go and back until proceed is called", () => {
    go("editor");
    let proceed: (() => void) | null = null;
    const remove = setLeaveGuard((p) => {
      proceed = p;
      return true;
    });
    go("settings");
    expect(router.screen).toBe("editor");
    proceed!();
    expect(router.screen).toBe("settings");
    // The guard is gone after proceeding.
    expect(back()).toBe(true);
    expect(router.screen).toBe("editor");
    remove();
  });

  it("back is guarded too, and a guard returning false lets it through", () => {
    go("workout");
    go("editor");
    let block = false;
    const remove = setLeaveGuard(() => block);
    expect(back()).toBe(true);
    expect(router.screen).toBe("workout");
    go("editor");
    block = true;
    expect(back()).toBe(true);
    expect(router.screen).toBe("editor");
    remove();
    expect(back()).toBe(true);
    expect(router.screen).toBe("workout");
  });

  it("back with an empty stack returns false without asking", () => {
    let asked = false;
    const remove = setLeaveGuard(() => (asked = true));
    expect(back()).toBe(false);
    expect(asked).toBe(false);
    remove();
  });
});

describe("backTo", () => {
  beforeEach(() => reset("home"));

  it("pops down to the screen, dropping what was opened since", () => {
    go("gear");
    go("bike");
    go("component");
    go("bike");
    backTo("gear");
    expect(router.screen).toBe("gear");
    expect(router.stack).toEqual(["home"]);
  });

  it("opens the screen when it isn't in the history", () => {
    go("bike");
    backTo("gear");
    expect(router.screen).toBe("gear");
    expect(router.stack).toEqual([]);
  });

  it("carries an anchor to the screen it opens", () => {
    go("settings", false, "devices");
    expect(router.screen).toBe("settings");
    expect(router.anchor).toBe("devices");
  });
});
