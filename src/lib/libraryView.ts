// Library list logic for the Library screen (pure, tested): category groups and length buckets,
// the chip row with counts, search, and the sections (rows of cards) shown.
// Categories themselves are computed in Rust (library.rs `categorize`).
import type { Category, WorkoutSummary } from "./library";
import { FREE_RIDE_COLOR, SWEET_SPOT_COLOR, ZONES } from "./chart";

/** Library categories: the six power zones (D-29, chart.ts `ZONES`) with sweet spot between
 *  tempo and threshold, plus Mixed and FTP test. The rules live in Rust (`library::categorize`). */
const zoneCat = (id: Category, i: number) => ({ id, label: ZONES[i].label, color: ZONES[i].color });
export const CATEGORIES: { id: Category; label: string; color: string }[] = [
  zoneCat("recovery", 0),
  zoneCat("endurance", 1),
  zoneCat("tempo", 2),
  { id: "sweetSpot", label: "Sweet spot", color: SWEET_SPOT_COLOR },
  zoneCat("threshold", 3),
  zoneCat("vo2max", 4),
  zoneCat("anaerobic", 5),
  { id: "mixed", label: "Mixed", color: ZONES[3].color },
  { id: "ftpTest", label: "FTP test", color: ZONES[5].color },
];

export const categoryLabel = (c: Category) => CATEGORIES.find((x) => x.id === c)?.label ?? c;
export const categoryColor = (c: Category) => CATEGORIES.find((x) => x.id === c)?.color ?? ZONES[1].color;

// ---- Groups ----

/** "Type" groups: categories merged into six sections. */
export type TypeGroup = "easy" | "tempo" | "threshold" | "vo2" | "mixed" | "ftpTest";
export const TYPE_GROUPS: { id: TypeGroup; label: string; categories: Category[] }[] = [
  { id: "easy", label: "Easy", categories: ["recovery", "endurance"] },
  { id: "tempo", label: "Tempo & sweet spot", categories: ["tempo", "sweetSpot"] },
  { id: "threshold", label: "Threshold", categories: ["threshold"] },
  { id: "vo2", label: "VO2max & sprints", categories: ["vo2max", "anaerobic"] },
  { id: "mixed", label: "Mixed", categories: ["mixed"] },
  { id: "ftpTest", label: "FTP test", categories: ["ftpTest"] },
];

/** "Length" groups: duration buckets `[min, max)` in seconds. */
export const DURATIONS = [
  { id: "short", label: "< 45 min", min: 0, max: 45 * 60 },
  { id: "medium", label: "45–75 min", min: 45 * 60, max: 75 * 60 },
  { id: "long", label: "75–105 min", min: 75 * 60, max: 105 * 60 },
  { id: "xlong", label: "> 105 min", min: 105 * 60, max: Infinity },
] as const;
export type LengthGroup = (typeof DURATIONS)[number]["id"];

export type GroupBy = "type" | "length";
export type GroupId = TypeGroup | LengthGroup;
/** The chip row: everything, favorites (only shown when there are some), or one group. */
export type Chip = "all" | "favorites" | GroupId;

export interface Filter {
  groupBy: GroupBy;
  chip: Chip;
  query: string;
}

export const DEFAULT_FILTER: Filter = { groupBy: "type", chip: "all", query: "" };

export interface GroupDef { id: GroupId; label: string }

/** The groups of a grouping, in display order. */
export function groupDefs(by: GroupBy): GroupDef[] {
  return by === "type"
    ? TYPE_GROUPS.map((g) => ({ id: g.id, label: g.label }))
    : DURATIONS.map((d) => ({ id: d.id, label: d.label }));
}

export function typeGroup(c: Category): TypeGroup {
  return TYPE_GROUPS.find((g) => g.categories.includes(c))?.id ?? "easy";
}

export function lengthGroup(durationS: number): LengthGroup {
  return (DURATIONS.find((d) => durationS >= d.min && durationS < d.max) ?? DURATIONS[0]).id;
}

export const groupOf = (w: WorkoutSummary, by: GroupBy): GroupId =>
  by === "type" ? typeGroup(w.category) : lengthGroup(w.durationS);

// ---- Search and order ----

const fold = (s: string) => s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

/** Every word of the query appears in the name, description, author, tags or category label. */
export function matchesQuery(w: WorkoutSummary, query: string): boolean {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = fold([w.name, w.description, w.author, ...w.tags, categoryLabel(w.category)].join(" "));
  return words.every((x) => hay.includes(x));
}

const byName = (a: WorkoutSummary, b: WorkoutSummary) =>
  a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true }) || a.id.localeCompare(b.id);

/** Sorted copy: shortest first, then by name. */
export const byLength = (list: WorkoutSummary[]) => [...list].sort((a, b) => a.durationS - b.durationS || byName(a, b));

// ---- Chips and sections ----

export interface ChipDef { id: Chip; label: string; count: number }

/** The chip row for a grouping: All, the groups, then ★ Favorites when any workout is a
 *  favorite. Counts honour the search. Empty groups keep their chip (count 0). */
export function chips(list: WorkoutSummary[], f: Filter): ChipDef[] {
  const base = list.filter((w) => matchesQuery(w, f.query));
  const out: ChipDef[] = [{ id: "all", label: "All", count: base.length }];
  for (const g of groupDefs(f.groupBy)) {
    out.push({ id: g.id, label: g.label, count: base.filter((w) => groupOf(w, f.groupBy) === g.id).length });
  }
  if (list.some((w) => w.favorite)) out.push({ id: "favorites", label: "★ Favorites", count: base.filter((w) => w.favorite).length });
  return out;
}

/** The chip actually applied: falls back to "all" when the chip doesn't exist in this grouping
 *  (or favorites when none is left). */
export function activeChip(list: WorkoutSummary[], f: Filter): Chip {
  if (f.chip === "all") return "all";
  if (f.chip === "favorites") return list.some((w) => w.favorite) ? "favorites" : "all";
  return groupDefs(f.groupBy).some((g) => g.id === f.chip) ? f.chip : "all";
}

export interface Section {
  id: "favorites" | GroupId;
  label: string;
  items: WorkoutSummary[];
}

/**
 * What the Library shows. Chip "all": a Favorites section first (if any match), then one section per
 * non-empty group. Another chip: only that group (or favorites), shown as a wrapping grid.
 * Every section is sorted by length, then name; the search applies everywhere.
 */
export function sections(list: WorkoutSummary[], f: Filter): Section[] {
  const base = byLength(list.filter((w) => matchesQuery(w, f.query)));
  const chip = activeChip(list, f);
  const favs: Section = { id: "favorites", label: "Favorites", items: base.filter((w) => w.favorite) };
  const groups: Section[] = groupDefs(f.groupBy).map((g) => ({
    ...g,
    items: base.filter((w) => groupOf(w, f.groupBy) === g.id),
  }));
  const all = [favs, ...groups];
  if (chip === "all") return all.filter((s) => s.items.length);
  return all.filter((s) => s.id === chip && s.items.length);
}

/** Zone bar parts: share (0–1) per chart zone and free ride, skipping empty ones. */
export function zoneParts(zoneS: number[], freeS: number): { label: string; color: string; s: number; share: number }[] {
  const parts: { label: string; color: string; s: number }[] = ZONES.map((z, i) => ({ label: z.name, color: z.color, s: zoneS[i] ?? 0 }));
  parts.push({ label: "Free", color: FREE_RIDE_COLOR, s: freeS });
  const total = parts.reduce((a, p) => a + p.s, 0);
  return total > 0 ? parts.filter((p) => p.s > 0).map((p) => ({ ...p, share: p.s / total })) : [];
}

// ---- Selection (select mode, to delete several workouts at once) ----

/** The ids of the workouts shown, once each (a favorite is in two sections under All). */
export function shownIds(shown: Section[]): string[] {
  return [...new Set(shown.flatMap((s) => s.items.map((w) => w.id)))];
}

/** A copy of the selection with `id` added, or removed when it was in. */
export function toggleId(sel: ReadonlySet<string>, id: string): Set<string> {
  const out = new Set(sel);
  if (!out.delete(id)) out.add(id);
  return out;
}

/** The selection plus every id of `ids` (select all shown; the rest of the selection stays). */
export const selectAll = (sel: ReadonlySet<string>, ids: string[]): Set<string> => new Set([...sel, ...ids]);

/** Every id of `ids` is selected (false when there is none). */
export const allSelected = (sel: ReadonlySet<string>, ids: string[]): boolean => ids.length > 0 && ids.every((id) => sel.has(id));

/** The selected workouts still in the library, in library order. */
export const selectedIn = (sel: ReadonlySet<string>, list: WorkoutSummary[]): WorkoutSummary[] => list.filter((w) => sel.has(w.id));
