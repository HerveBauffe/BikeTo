import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Block } from "./library";
import {
  blockSummary,
  blockDuration, debounce, dropIndex, duplicateRow, emptyWorkout, formatDuration, insertAt, isDirty, latestOnly,
  moveItem, newBlock, parseDuration, removeAt, snapshot, stepDuration, stepGrid, toRows,
  BLOCK_TYPES,
} from "./editorModel";

describe("list operations", () => {
  it("moves, removes and inserts without touching the input", () => {
    const a = [1, 2, 3, 4];
    expect(moveItem(a, 0, 2)).toEqual([2, 3, 1, 4]);
    expect(moveItem(a, 3, 0)).toEqual([4, 1, 2, 3]);
    expect(moveItem(a, 1, 99)).toEqual([1, 3, 4, 2]);
    expect(moveItem(a, 1, 1)).toBe(a);
    expect(moveItem(a, 9, 0)).toBe(a);
    expect(removeAt(a, 1)).toEqual([1, 3, 4]);
    expect(removeAt(a, 7)).toBe(a);
    expect(insertAt(a, 2, 9)).toEqual([1, 2, 9, 3, 4]);
    expect(insertAt(a, 99, 9)).toEqual([1, 2, 3, 4, 9]);
    expect(a).toEqual([1, 2, 3, 4]);
  });

  it("duplicates a row deeply with a new key", () => {
    const rows = toRows([newBlock("steady"), { ...newBlock("intervals"), cues: [{ offset_s: 0, message: "Go" }] }]);
    const d = duplicateRow(rows, 1);
    expect(d).toHaveLength(3);
    expect(d[2].block).toEqual(rows[1].block);
    expect(d[2].block).not.toBe(rows[1].block);
    expect(new Set(d.map((r) => r.key)).size).toBe(3);
    expect(duplicateRow(rows, 5)).toBe(rows);
  });

  it("finds the drop index from the pointer position", () => {
    const rects = [0, 1, 2, 3].map((i) => ({ top: i * 100, bottom: i * 100 + 90 }));
    expect(dropIndex(10, rects, 2)).toBe(0);
    expect(dropIndex(150, rects, 0)).toBe(1);
    expect(dropIndex(400, rects, 0)).toBe(3);
    expect(dropIndex(230, rects, 3)).toBe(2);
  });
});

describe("blocks", () => {
  it("has defaults for every type", () => {
    for (const t of BLOCK_TYPES) expect(newBlock(t.type).type).toBe(t.type);
    expect(blockDuration(newBlock("intervals"))).toBe(600);
    expect(blockDuration(newBlock("steady"))).toBe(300);
  });
});

describe("blockSummary", () => {
  it("says what a block is on one line", () => {
    expect(blockSummary(newBlock("steady"))).toEqual({ name: "Steady", power: "65 %" });
    expect(blockSummary(newBlock("intervals"))).toEqual({ name: "Intervals, 5 times", power: "110 %, 55 %" });
    expect(blockSummary({ ...newBlock("intervals"), repeat: 1 } as Block).name).toBe("Intervals, 1 time");
    expect(blockSummary({ ...newBlock("ramp"), role: "warmup" } as Block)).toEqual({ name: "Warm-up", power: "50 to 75 %" });
    expect(blockSummary(newBlock("free_ride"))).toEqual({ name: "Free ride", power: "" });
  });
});

describe("numbers", () => {
  it("steps durations on a grid that gets coarser", () => {
    expect(stepDuration(20, 1)).toBe(25);
    expect(stepDuration(22, 1)).toBe(25);
    expect(stepDuration(60, 1)).toBe(75);
    expect(stepDuration(60, -1)).toBe(55);
    expect(stepDuration(300, -1)).toBe(285);
    expect(stepDuration(1200, 1)).toBe(1260);
    expect(stepDuration(5, -1)).toBe(1);
    expect(stepDuration(5, -1, 0)).toBe(0);
  });

  it("steps on a grid within bounds", () => {
    expect(stepGrid(88, 1, 5, 0, 500)).toBe(90);
    expect(stepGrid(88, -1, 5, 0, 500)).toBe(85);
    expect(stepGrid(90, 1, 5, 0, 500)).toBe(95);
    expect(stepGrid(0, -1, 5, 0, 500)).toBe(0);
    expect(stepGrid(0.7 * 100, 1, 5, 0, 500)).toBe(75);
  });

  it("formats and parses durations", () => {
    expect(formatDuration(90)).toBe("1:30");
    expect(formatDuration(3720)).toBe("1:02:00");
    expect(parseDuration("90")).toBe(90);
    expect(parseDuration("1:30")).toBe(90);
    expect(parseDuration("1:02:00")).toBe(3720);
    expect(parseDuration("5m")).toBe(300);
    expect(parseDuration("1m30s")).toBe(90);
    expect(parseDuration("1m30")).toBe(90);
    expect(parseDuration("1h5m")).toBe(3900);
    expect(parseDuration("45s")).toBe(45);
    expect(parseDuration(" 2 m ")).toBe(120);
    expect(parseDuration("")).toBeNull();
    expect(parseDuration("1:75")).toBeNull();
    expect(parseDuration("abc")).toBeNull();
  });
});

describe("dirty", () => {
  it("compares with the loaded snapshot", () => {
    const w = { ...emptyWorkout(), name: "A", blocks: [newBlock("steady")] };
    const s = snapshot(w);
    expect(isDirty(s, structuredClone(w))).toBe(false);
    expect(isDirty(s, { ...w, name: "B" })).toBe(true);
  });
});

describe("timing", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("debounces to the last call, with flush and cancel", () => {
    const f = vi.fn();
    const d = debounce(f, 100);
    d(1);
    d(2);
    expect(d.pending()).toBe(true);
    vi.advanceTimersByTime(99);
    expect(f).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(f).toHaveBeenCalledOnce();
    expect(f).toHaveBeenLastCalledWith(2);
    d(3);
    d.flush();
    expect(f).toHaveBeenLastCalledWith(3);
    expect(d.pending()).toBe(false);
    d(4);
    d.cancel();
    vi.advanceTimersByTime(200);
    expect(f).toHaveBeenCalledTimes(2);
    d.flush();
    expect(f).toHaveBeenCalledTimes(2);
  });

  it("drops stale async results", async () => {
    vi.useRealTimers();
    const wrap = latestOnly();
    let r1!: (v: number) => void;
    const p1 = wrap(new Promise<number>((r) => (r1 = r)));
    const p2 = wrap(Promise.resolve(2));
    r1(1);
    expect(await p1).toBeNull();
    expect(await p2).toEqual({ value: 2 });
  });
});
