import { describe, expect, it } from "vitest";
import type { WorkoutSummary } from "./library";
import {
  CATEGORIES, DEFAULT_FILTER, TYPE_GROUPS, activeChip, byLength, categoryColor, categoryLabel, chips, groupOf,
  lengthGroup, matchesQuery, sections, typeGroup, zoneParts, type Filter,
  allSelected, selectAll, selectedIn, shownIds, toggleId,
} from "./libraryView";
import { SWEET_SPOT_COLOR, ZONES } from "./chart";

const w = (p: Partial<WorkoutSummary> & { id: string }): WorkoutSummary => ({
  name: p.id, description: "", author: "", tags: [], category: "endurance", categoryAuto: true, favorite: false,
  source: "created", createdAt: 0, updatedAt: 0, lastRiddenAt: null, durationS: 3600, tss: 50, if: 0.7,
  zoneS: [0, 0, 0, 0, 0, 0], freeS: 0, segments: [], mainSet: "", mainSetPower: null, ...p,
});

const LIST = [
  w({ id: "a", name: "Sweet Spot 3×8", category: "sweetSpot", durationS: 2700, favorite: true }),
  w({ id: "b", name: "endurance 1 h", category: "endurance", durationS: 3600, description: "Zone 2, steady" }),
  w({ id: "c", name: "30/30 VO2", category: "vo2max", durationS: 2640 }),
  w({ id: "d", name: "Long Z2", category: "endurance", durationS: 7200, tags: ["Base"] }),
  w({ id: "e", name: "Café spin", category: "recovery", durationS: 1800 }),
  w({ id: "f", name: "Tabata", category: "anaerobic", durationS: 2640 }),
  w({ id: "g", name: "Ramp Test", category: "ftpTest", durationS: 1500 }),
  w({ id: "h", name: "Pyramid", category: "mixed", durationS: 5400 }),
];
const noFav = LIST.map((x) => ({ ...x, favorite: false }));
const ids = (l: WorkoutSummary[]) => l.map((x) => x.id);
const F = (p: Partial<Filter> = {}): Filter => ({ ...DEFAULT_FILTER, ...p });

describe("library view", () => {
  it("labels and colours every category", () => {
    expect(CATEGORIES.map((c) => c.id)).toEqual([
      "recovery", "endurance", "tempo", "sweetSpot", "threshold", "vo2max", "anaerobic", "mixed", "ftpTest",
    ]);
    expect(categoryLabel("vo2max")).toBe("VO2max");
    expect(categoryLabel("sweetSpot")).toBe("Sweet spot");
    expect(categoryLabel("ftpTest")).toBe("FTP test");
    expect(categoryLabel("mixed")).toBe("Mixed");
    expect(categoryColor("recovery")).toBe(ZONES[0].color);
    expect(categoryColor("anaerobic")).toBe(ZONES[5].color);
    expect(categoryColor("sweetSpot")).toBe(SWEET_SPOT_COLOR);
  });

  it("uses the D-31 palette", () => {
    expect(ZONES.map((z) => z.color)).toEqual(["#8a8a84", "#5bb8a0", "#e8c25a", "#e8875a", "#e0504a", "#b583e0"]);
  });

  it("merges categories into type groups", () => {
    expect(TYPE_GROUPS.flatMap((g) => g.categories).sort()).toEqual(CATEGORIES.map((c) => c.id).sort());
    expect(TYPE_GROUPS.flatMap((g) => g.categories).map((c) => [c, typeGroup(c)])).toEqual([
      ["recovery", "easy"], ["endurance", "easy"], ["tempo", "tempo"], ["sweetSpot", "tempo"], ["threshold", "threshold"],
      ["vo2max", "vo2"], ["anaerobic", "vo2"], ["mixed", "mixed"], ["ftpTest", "ftpTest"],
    ]);
  });

  it("buckets lengths as [min, max)", () => {
    expect(lengthGroup(2699)).toBe("short");
    expect(lengthGroup(2700)).toBe("medium");
    expect(lengthGroup(4499)).toBe("medium");
    expect(lengthGroup(4500)).toBe("long");
    expect(lengthGroup(6299)).toBe("long");
    expect(lengthGroup(6300)).toBe("xlong");
    expect(groupOf(LIST[3], "length")).toBe("xlong");
    expect(groupOf(LIST[3], "type")).toBe("easy");
  });

  it("searches name, description, tags and category, accent- and case-insensitively", () => {
    expect(matchesQuery(LIST[0], "sweet 3")).toBe(true);
    expect(matchesQuery(LIST[1], "STEADY zone")).toBe(true);
    expect(matchesQuery(LIST[3], "base")).toBe(true);
    expect(matchesQuery(LIST[4], "cafe")).toBe(true);
    expect(matchesQuery(LIST[2], "vo2max")).toBe(true);
    expect(matchesQuery(LIST[2], "tempo")).toBe(false);
    expect(matchesQuery(LIST[2], "   ")).toBe(true);
  });

  it("sorts by length, then name", () => {
    expect(ids(byLength(LIST))).toEqual(["g", "e", "c", "f", "a", "b", "h", "d"]);
    expect(ids(LIST)).toEqual(["a", "b", "c", "d", "e", "f", "g", "h"]);
  });

  it("builds the chip row with counts, favorites last and only when there are some", () => {
    const c = chips(LIST, F());
    expect(c.map((x) => x.id)).toEqual(["all", "easy", "tempo", "threshold", "vo2", "mixed", "ftpTest", "favorites"]);
    expect(c.map((x) => x.count)).toEqual([8, 3, 1, 0, 2, 1, 1, 1]);
    expect(chips(noFav, F()).some((x) => x.id === "favorites")).toBe(false);
    const len = chips(LIST, F({ groupBy: "length" }));
    expect(len.map((x) => [x.id, x.count])).toEqual([
      ["all", 8], ["short", 4], ["medium", 2], ["long", 1], ["xlong", 1], ["favorites", 1],
    ]);
    // counts follow the search
    expect(chips(LIST, F({ query: "z2" })).find((x) => x.id === "easy")?.count).toBe(1);
  });

  it("shows favorites then non-empty groups for All", () => {
    const s = sections(LIST, F());
    expect(s.map((x) => x.id)).toEqual(["favorites", "easy", "tempo", "vo2", "mixed", "ftpTest"]);
    expect(ids(s[1].items)).toEqual(["e", "b", "d"]);
    expect(ids(s[3].items)).toEqual(["c", "f"]);
    expect(s[1].label).toBe("Easy");
    const byLen = sections(LIST, F({ groupBy: "length" }));
    expect(byLen.map((x) => x.id)).toEqual(["favorites", "short", "medium", "long", "xlong"]);
    expect(ids(byLen[1].items)).toEqual(["g", "e", "c", "f"]);
  });

  it("shows only the chosen group, honouring the search", () => {
    expect(sections(LIST, F({ chip: "easy" })).map((x) => [x.id, ids(x.items)])).toEqual([["easy", ["e", "b", "d"]]]);
    expect(sections(LIST, F({ chip: "favorites" })).map((x) => x.id)).toEqual(["favorites"]);
    expect(sections(LIST, F({ chip: "threshold" }))).toEqual([]);
    expect(ids(sections(LIST, F({ chip: "easy", query: "long" }))[0].items)).toEqual(["d"]);
    expect(sections(LIST, F({ query: "nothing matches" }))).toEqual([]);
  });

  it("falls back to All for a chip of the other grouping or favorites without any", () => {
    expect(activeChip(LIST, F({ chip: "short" }))).toBe("all");
    expect(activeChip(LIST, F({ groupBy: "length", chip: "short" }))).toBe("short");
    expect(activeChip(LIST, F({ groupBy: "length", chip: "easy" }))).toBe("all");
    expect(activeChip(noFav, F({ chip: "favorites" }))).toBe("all");
    expect(sections(noFav, F({ chip: "favorites" })).map((x) => x.id)).toEqual(["easy", "tempo", "vo2", "mixed", "ftpTest"]);
  });

  it("splits the zone bar into shares, skipping empty zones", () => {
    const p = zoneParts([600, 0, 0, 1200, 0, 0], 1200);
    expect(p.map((x) => x.label)).toEqual(["Z1", "Z4", "Free"]);
    expect(p.map((x) => x.share)).toEqual([0.2, 0.4, 0.4]);
    expect(p[1].color).toBe(ZONES[3].color);
    expect(zoneParts([0, 0, 0, 0, 0, 0], 0)).toEqual([]);
  });
});

describe("selection", () => {
  it("lists each shown workout once (a favorite is in two sections under All)", () => {
    const all = shownIds(sections(LIST, F()));
    expect(all.filter((x) => x === "a")).toHaveLength(1);
    expect([...all].sort()).toEqual(ids(LIST).sort());
    expect(shownIds(sections(LIST, F({ chip: "easy" })))).toEqual(["e", "b", "d"]);
    expect(shownIds(sections(LIST, F({ query: "tabata" })))).toEqual(["f"]);
    expect(shownIds([])).toEqual([]);
  });

  it("toggles an id without touching the original set", () => {
    const s0 = new Set(["a"]);
    const s1 = toggleId(s0, "b");
    expect([...s1].sort()).toEqual(["a", "b"]);
    expect([...toggleId(s1, "a")]).toEqual(["b"]);
    expect([...s0]).toEqual(["a"]);
  });

  it("select all shown adds the shown ones and keeps the rest (across chips)", () => {
    const easy = shownIds(sections(LIST, F({ chip: "easy" })));
    const s = selectAll(new Set(["c"]), easy);
    expect([...s].sort()).toEqual(["b", "c", "d", "e"]);
    expect(allSelected(s, easy)).toBe(true);
    expect(allSelected(s, shownIds(sections(LIST, F())))).toBe(false);
    expect(allSelected(s, [])).toBe(false);
  });

  it("keeps only the selected workouts still in the library", () => {
    expect(ids(selectedIn(new Set(["c", "gone", "a"]), LIST))).toEqual(["a", "c"]);
  });
});
