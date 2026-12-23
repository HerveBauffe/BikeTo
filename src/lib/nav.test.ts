import { describe, expect, it } from "vitest";
import { TABS, activeTab } from "./nav";
import type { Screen } from "./stores/router.svelte";

describe("navigation", () => {
  it("has four tabs; the month and Settings open from Today", () => {
    expect(TABS.map((t) => t.screen)).toEqual(["home", "dashboard", "library", "gear"]);
  });

  it.each<[Screen, Screen | null]>([
    ["home", "home"], ["library", "library"], ["workout", "library"], ["editor", "library"],
    ["calendar", "home"], ["activity", "home"], ["plan", "home"], ["planGrid", "home"], ["week", "home"],
    ["dashboard", "dashboard"],
    ["gear", "gear"], ["bike", "gear"], ["component", "gear"],
    ["settings", "home"],
    ["ride", null], ["summary", null],
  ])("%s lights %s", (screen, tab) => {
    expect(activeTab(screen)).toBe(tab);
  });
});
