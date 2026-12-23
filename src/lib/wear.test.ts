import { describe, expect, it } from "vitest";
import {
  amountText, backfillText, barPct, componentTree, defaultsChanged, defaultsText, distText, isCycling,
  kmFrom, kmTo, msOfDay, parentKey, parentName, parentOfKey, progressText, remainingText, rideTypeOfSport,
  sameParent, sportOfRideType, subtreeIds, worstTask, type ComponentView, type Parent, type TaskView,
} from "./wear";
import { dayOf } from "./analytics";

const comp = (id: string, parent: Parent | null, p: Partial<ComponentView> = {}): ComponentView => ({
  id, updatedAt: 0, deleted: false, createdAt: 0, name: id, kind: "other", notes: null, startKm: 0, startHours: 0,
  installs: [], retiredAt: null, usage: { km: 0, hours: 0, rides: 0, daysUsed: 0, lastRide: null },
  sinceInstall: null, parent, bikeId: null, path: "", childIds: [], ...p,
});

const task = (p: Partial<TaskView>): TaskView => ({
  id: "t", updatedAt: 0, deleted: false, createdAt: 0, target: { bike: "B" }, name: "Wax", interval: { unit: "km", value: 300 },
  since: 0, log: [], targetName: "Road", bikeId: "B", lastDone: 0, used: 0, progress: 0, remaining: 300, status: "ok", ...p,
});

describe("ride type ⇄ sport", () => {
  it("maps both ways", () => {
    expect(sportOfRideType("indoor")).toBe("indoorCycling");
    expect(sportOfRideType("road")).toBe("cycling");
    expect(sportOfRideType("gravel")).toBe("gravelCycling");
    expect(sportOfRideType("mtb")).toBe("mountainBiking");
    expect(rideTypeOfSport("mountainBiking")).toBe("mtb");
    expect(rideTypeOfSport("cycling")).toBe("road");
    expect(rideTypeOfSport("running")).toBeNull();
    expect(isCycling("gravelCycling")).toBe(true);
    expect(isCycling("walking")).toBe(false);
  });
});

describe("units and amounts", () => {
  it("converts km and miles", () => {
    expect(kmTo(1.609344, "mi")).toBeCloseTo(1);
    expect(kmFrom(1, "mi")).toBeCloseTo(1.609344);
    expect(kmTo(5, "km")).toBe(5);
    expect(distText(1234.4, "km")).toBe("1234 km");
    expect(distText(160.9344, "mi")).toBe("100 mi");
    expect(distText(2.5, "km")).toBe("2.5 km");
    expect(distText(0, "km")).toBe("0 km");
  });

  it("formats amounts per unit", () => {
    expect(amountText(300, "km", "km")).toBe("300 km");
    expect(amountText(40, "hours", "km")).toBe("40 h");
    expect(amountText(1, "days", "km")).toBe("1 day");
    expect(amountText(12.7, "days", "km")).toBe("12 days");
    expect(amountText(1, "daysUsed", "mi")).toBe("1 ride day");
  });

  it("progress and remaining", () => {
    const t = task({ used: 312, remaining: -12 });
    expect(progressText(t, "km")).toBe("312 / 300 km");
    expect(remainingText(t, "km")).toBe("12 km over");
    expect(remainingText(task({ remaining: 88 }), "km")).toBe("88 km left");
    expect(remainingText(task({ remaining: 0 }), "km")).toBe("due now");
    expect(progressText(task({ used: 40.6, interval: { unit: "days", value: 30 } }), "km")).toBe("40 / 30 days");
    expect(progressText(task({ used: 160.9344, interval: { unit: "km", value: 321.8688 } }), "mi")).toBe("100 / 200 mi");
  });

  it("bar width is clamped", () => {
    expect(barPct(0.5)).toBe(50);
    expect(barPct(1.4)).toBe(100);
    expect(barPct(-1)).toBe(0);
    expect(barPct(NaN)).toBe(0);
  });
});

describe("dates", () => {
  it("today is now, a past day is its local noon", () => {
    const now = new Date(2026, 10, 22, 18, 30).getTime();
    expect(msOfDay(dayOf(now), now)).toBe(now);
    expect(msOfDay("2026-12-01", now)).toBe(now);
    expect(msOfDay("2026-03-03", now)).toBe(new Date(2026, 2, 3, 12).getTime());
  });
});

describe("parents and trees", () => {
  it("parent keys round-trip", () => {
    expect(parentOfKey(parentKey({ bike: "B" }))).toEqual({ bike: "B" });
    expect(parentOfKey(parentKey({ component: "C" }))).toEqual({ component: "C" });
    expect(parentOfKey(parentKey(null))).toBeNull();
    expect(sameParent({ bike: "x" }, { component: "x" })).toBe(false);
  });

  const list = [
    comp("wheel", { bike: "B" }),
    comp("chain", { bike: "B" }),
    comp("tyre", { component: "wheel" }),
    comp("tube", { component: "tyre" }),
    comp("old", { bike: "B" }, { retiredAt: 5 }),
    comp("spare", null),
    comp("other", { bike: "X" }),
  ];

  it("builds the tree depth first", () => {
    expect(componentTree(list, { bike: "B" }).map((r) => `${r.c.id}:${r.depth}`)).toEqual(["wheel:0", "tyre:1", "tube:2", "chain:0"]);
    expect(subtreeIds(list, "wheel")).toEqual(new Set(["wheel", "tyre", "tube"]));
  });

  it("names parents", () => {
    const o = { bikes: [{ id: "B", name: "Road" }] as never, components: [comp("wheel", { bike: "B" }, { path: "Road", name: "Rear wheel" })] };
    expect(parentName({ bike: "B" }, o)).toBe("Road");
    expect(parentName({ component: "wheel" }, o)).toBe("Road › Rear wheel");
    expect(parentName(null, o)).toBe("Spare");
  });

  it("worst task skips inactive ones", () => {
    const ts = [
      task({ id: "a", progress: 0.5 }),
      task({ id: "b", progress: 2, status: "inactive" }),
      task({ id: "c", progress: 0.9, status: "soon" }),
      task({ id: "d", progress: 3, target: { component: "x" } }),
    ];
    expect(worstTask(ts, { bike: "B" })?.id).toBe("c");
    expect(worstTask(ts, { bike: "none" })).toBeNull();
  });
});

describe("defaults", () => {
  it("text and change detection", () => {
    expect(defaultsText(["road", "indoor"])).toBe("Default for Indoor, Road");
    expect(defaultsText([])).toBe("");
    const a = [{ rideType: "road" as const, from: "2026-03-03" }];
    expect(defaultsChanged(a, [{ rideType: "road", from: "2026-03-03" }])).toBe(false);
    expect(defaultsChanged(a, [{ rideType: "road", from: "2026-03-04" }])).toBe(true);
    expect(defaultsChanged(a, [])).toBe(true);
  });

  it("backfill prompt text", () => {
    expect(backfillText(12, [{ rideType: "road", from: "2026-03-03" }])).toBe("12 past road rides since 3 Mar 2026");
    expect(backfillText(1, [{ rideType: "mtb", from: "2026-05-01" }, { rideType: "gravel", from: "2026-04-01" }]))
      .toBe("1 past gravel / MTB ride since 1 Apr 2026");
  });
});
