import { beforeEach, expect, it, vi } from "vitest";
import { closeOnEscape } from "./escape";
import { goBack } from "./shell";
import { go, reset, router } from "./stores/router.svelte";

beforeEach(() => reset("home"));

it("closes the open sheet first, then goes back, then leaves", () => {
  go("calendar");
  const close = vi.fn();
  const off = closeOnEscape(close);
  expect(goBack()).toBe(true);
  expect(close).toHaveBeenCalledOnce();
  expect(router.screen).toBe("calendar");
  off();
  expect(goBack()).toBe(true);
  expect(router.screen).toBe("home");
  expect(goBack()).toBe(false);
});

it("never leaves a ride", () => {
  go("ride");
  expect(goBack()).toBe(true);
  expect(router.screen).toBe("ride");
});
