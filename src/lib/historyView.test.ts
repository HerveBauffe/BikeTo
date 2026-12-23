import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import type { Activity } from "./activities";
import { NO_FILTER, filterHistory, groupHistory, historyYears } from "./historyView";

const act = (id: string, y: number, m: number, d: number, p: Partial<Activity> = {}): Activity =>
  ({ id, startTime: new Date(y, m - 1, d, 12).getTime(), sport: "indoorCycling", movingS: 3600, tss: 50, bikeId: null, ...p }) as Activity;

const list = [
  act("a", 2026, 12, 11, { bikeId: "B" }),
  act("b", 2026, 12, 7, { sport: "cycling", tss: null }),
  act("c", 2026, 12, 6, { sport: "running" }),
  act("d", 2026, 11, 30),
  act("e", 2026, 1, 1),
  act("f", 2025, 12, 31, { sport: "gravelCycling", bikeId: "B" }),
];
const ids = (l: Activity[]) => l.map((a) => a.id).join("");

describe("history groups", () => {
  it("by week", () => {
    const g = groupHistory(list, "week", "2026-12-11");
    expect(g.map((x) => [x.label, ids(x.items)])).toEqual([
      ["This week", "ab"], ["Last week", "cd"], ["29 Dec 2025 – 4 Jan 2026", "ef"],
    ]);
    expect([g[0].movingS, g[0].load]).toEqual([7200, 50]);
    expect(groupHistory([list[3]], "week", "2027-01-20")[0].label).toBe("30 Nov – 6 Dec 2026");
  });

  it("by month", () => {
    expect(groupHistory(list, "month", "2026-12-11").map((x) => [x.label, ids(x.items)])).toEqual([
      ["December 2026", "abc"], ["November 2026", "d"], ["January 2026", "e"], ["December 2025", "f"],
    ]);
  });

  it("filters", () => {
    const f = (p: Partial<typeof NO_FILTER>) => ids(filterHistory(list, { ...NO_FILTER, ...p }));
    expect(f({})).toBe("abcdef");
    expect([f({ type: "indoor" }), f({ type: "outdoor" }), f({ type: "other" })]).toEqual(["ade", "bf", "c"]);
    expect([f({ bike: "B" }), f({ bike: "none" })]).toEqual(["af", "bde"]);
    expect(f({ year: "2025" })).toBe("f");
    expect(f({ year: "2026", bike: "B" })).toBe("a");
    expect(historyYears(list)).toEqual(["2026", "2025"]);
  });
});
