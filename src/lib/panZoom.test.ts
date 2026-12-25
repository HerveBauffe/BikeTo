import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { barWindow, pager, sidewaysPx, swipeDir } from "./panZoom";

const wheel = (p: Partial<WheelEvent>) => ({ deltaX: 0, deltaY: 0, deltaMode: 0, shiftKey: false, ctrlKey: false, metaKey: false, ...p });

describe("sideways wheel", () => {
  it("takes a third of a mostly horizontal movement, or of Shift and the wheel", () => {
    expect(sidewaysPx(wheel({ deltaX: 30, deltaY: 4 }))).toBeCloseTo(10);
    expect(sidewaysPx(wheel({ deltaX: 4, deltaY: 30 }))).toBe(0);
    expect(sidewaysPx(wheel({ deltaY: -100, shiftKey: true }))).toBeCloseTo(-33.3, 1);
    expect(sidewaysPx(wheel({ deltaX: 3, deltaMode: 1 }))).toBeCloseTo(16);
  });
  it("leaves the zoom alone", () => {
    expect(sidewaysPx(wheel({ deltaX: 30, ctrlKey: true }))).toBe(0);
  });
});

describe("pager", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());
  it("turns one page per gesture, however long it runs on", () => {
    const turn = vi.fn();
    const scroll = pager(turn);
    for (let i = 0; i < 40; i++) {
      scroll(20);
      vi.advanceTimersByTime(16);
    }
    expect(turn.mock.calls).toEqual([[1]]);
    vi.advanceTimersByTime(300);
    scroll(-100);
    expect(turn.mock.calls).toEqual([[1], [-1]]);
  });
  it("ignores a slight movement", () => {
    const turn = vi.fn();
    const scroll = pager(turn);
    scroll(30);
    vi.advanceTimersByTime(300);
    scroll(40);
    expect(turn).not.toHaveBeenCalled();
  });
});

it("a swipe is long and sideways", () => {
  expect([swipeDir(-80, 10), swipeDir(80, 10), swipeDir(30, 0), swipeDir(80, 60)]).toEqual([1, -1, 0, 0]);
});

it("bars: the last ones, or those up to a given one", () => {
  expect(barWindow(null, 12, 100)).toEqual({ end: 99, length: 12 });
  expect(barWindow(3, 12, 100)).toEqual({ end: 11, length: 12 });
  expect(barWindow(null, 12, 5)).toEqual({ end: 4, length: 5 });
});
