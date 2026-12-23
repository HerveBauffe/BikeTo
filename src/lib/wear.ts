// Bikes, components and maintenance tasks (D-38): typed wrappers
// around the wear commands (src-tauri/src/wear.rs, serde camelCase; keep in sync by hand) and the
// pure helpers behind the Gear, Bike and Component screens (tested in wear.test.ts).
import { invoke } from "@tauri-apps/api/core";
import type { Sport } from "./activities";
import type { Units } from "./settings";
import { KM_PER_MI } from "./settings";
import { dayOf, tzOffsetMin, type Day } from "./analytics";

// ---- types ----

export type RideType = "indoor" | "road" | "gravel" | "mtb";
export type BikeKind = RideType | "other";
export type ComponentKind =
  | "chain" | "cassette" | "chainring" | "crankset" | "derailleur" | "wheel" | "tyre" | "tube"
  | "brakePads" | "rotor" | "cables" | "barTape" | "saddle" | "pedals" | "bottomBracket" | "headset"
  | "battery" | "other";
export type Parent = { bike: string } | { component: string };
export type IntervalUnit = "km" | "hours" | "days" | "daysUsed";
export type TaskStatus = "ok" | "soon" | "due" | "overdue" | "inactive";

export interface BikeDefault { rideType: RideType; from: Day }

export interface Bike {
  id: string;
  updatedAt: number;
  deleted: boolean;
  createdAt: number;
  name: string;
  kind: BikeKind;
  notes: string | null;
  /** Usage before tracking (≥ 0). */
  startKm: number;
  startHours: number;
  /** At most one entry per ride type. */
  defaults: BikeDefault[];
  /** ms */
  retiredAt: number | null;
}

/** One install: in a bike or a component, from–to (ms; `to` null = still installed). */
export interface Install { parent: Parent; from: number; to: number | null }

export interface Component {
  id: string;
  updatedAt: number;
  deleted: boolean;
  createdAt: number;
  name: string;
  kind: ComponentKind;
  notes: string | null;
  startKm: number;
  startHours: number;
  /** Sorted by `from`. */
  installs: Install[];
  retiredAt: number | null;
}

export interface Interval { unit: IntervalUnit; value: number }
export interface LogEntry { id: string; at: number; note: string | null }

export interface Task {
  id: string;
  updatedAt: number;
  deleted: boolean;
  createdAt: number;
  target: Parent;
  name: string;
  interval: Interval;
  /** Counting start while the log is empty (ms). */
  since: number;
  /** Sorted by `at`; the last one is the last done. */
  log: LogEntry[];
}

export interface Usage { km: number; hours: number; rides: number; daysUsed: number; lastRide: number | null }

export type BikeView = Bike & {
  usage: Usage;
  /** Ride types it is the default for today. */
  defaultNow: RideType[];
  /** Installed now, directly on the bike. */
  componentIds: string[];
  dueCount: number;
  overdueCount: number;
};

export type ComponentView = Component & {
  usage: Usage;
  sinceInstall: { km: number; hours: number } | null;
  /** Where it is now (null = spare). */
  parent: Parent | null;
  /** The bike it is on now, through nesting. */
  bikeId: string | null;
  /** "Road bike › Rear wheel"; "" when spare. */
  path: string;
  childIds: string[];
};

export type TaskView = Task & {
  targetName: string;
  bikeId: string | null;
  lastDone: number;
  /** In the interval unit. */
  used: number;
  progress: number;
  remaining: number;
  status: TaskStatus;
};

export interface GearOverview { bikes: BikeView[]; components: ComponentView[]; tasks: TaskView[]; alerts: TaskView[] }

export interface BikeInput {
  id: string | null;
  name: string;
  kind: BikeKind;
  notes: string | null;
  startKm: number;
  startHours: number;
  defaults: BikeDefault[];
  retiredAt: number | null;
}

export interface ComponentInput {
  id: string | null;
  name: string;
  kind: ComponentKind;
  notes: string | null;
  startKm: number;
  startHours: number;
  /** New components only: install right away. */
  parent: Parent | null;
  at: number | null;
}

export interface TaskInput { id: string | null; target: Parent; name: string; interval: Interval; since: number }

export interface BackfillPreview { unassigned: number; otherBike: number }

// ---- commands ----

// `tzOffsetMin` (optional on the Rust side): local days for "days" tasks and default bikes (D-33).
export const gearOverview = () => invoke<GearOverview>("gear_overview", { tzOffsetMin: tzOffsetMin() });

export const bikeSave = (bike: BikeInput) => invoke<Bike>("bike_save", { bike });
export const bikeDelete = (id: string) => invoke<null>("bike_delete", { id });
export const bikeBackfillPreview = (id: string) => invoke<BackfillPreview>("bike_backfill_preview", { id, tzOffsetMin: tzOffsetMin() });
export const bikeBackfill = (id: string, overwrite: boolean) => invoke<number>("bike_backfill", { id, overwrite, tzOffsetMin: tzOffsetMin() });

export const componentSave = (component: ComponentInput) => invoke<Component>("component_save", { component });
export const componentInstall = (id: string, parent: Parent | null, at: number) =>
  invoke<Component>("component_install", { id, parent, at });
export const componentSetInstalls = (id: string, installs: Install[]) =>
  invoke<Component>("component_set_installs", { id, installs });
export const componentRetire = (id: string, at: number) => invoke<Component>("component_retire", { id, at });
export const componentReplace = (id: string, name: string, at: number, copyTasks: boolean) =>
  invoke<Component>("component_replace", { id, name, at, copyTasks });
export const componentDelete = (id: string) => invoke<null>("component_delete", { id });

export const maintenanceSave = (task: TaskInput) => invoke<Task>("maintenance_save", { task });
export const maintenanceDone = (id: string, at: number, note: string | null) =>
  invoke<Task>("maintenance_done", { id, at, note });
export const maintenanceLogDelete = (id: string, logId: string) => invoke<Task>("maintenance_log_delete", { id, logId });
export const maintenanceDelete = (id: string) => invoke<null>("maintenance_delete", { id });

// ---- labels ----

export const RIDE_TYPES: { value: RideType; label: string }[] = [
  { value: "indoor", label: "Indoor" },
  { value: "road", label: "Road" },
  { value: "gravel", label: "Gravel" },
  { value: "mtb", label: "MTB" },
];
export const rideTypeLabel = (t: RideType) => RIDE_TYPES.find((r) => r.value === t)?.label ?? t;

export const BIKE_KINDS: { value: BikeKind; label: string }[] = [...RIDE_TYPES, { value: "other", label: "Other" }];
export const bikeKindLabel = (k: BikeKind) => BIKE_KINDS.find((r) => r.value === k)?.label ?? k;

export const COMPONENT_KINDS: { value: ComponentKind; label: string }[] = [
  { value: "chain", label: "Chain" },
  { value: "cassette", label: "Cassette" },
  { value: "chainring", label: "Chainring" },
  { value: "crankset", label: "Crankset" },
  { value: "derailleur", label: "Derailleur" },
  { value: "wheel", label: "Wheel" },
  { value: "tyre", label: "Tyre" },
  { value: "tube", label: "Tube" },
  { value: "brakePads", label: "Brake pads" },
  { value: "rotor", label: "Rotor" },
  { value: "cables", label: "Cables" },
  { value: "barTape", label: "Bar tape" },
  { value: "saddle", label: "Saddle" },
  { value: "pedals", label: "Pedals" },
  { value: "bottomBracket", label: "Bottom bracket" },
  { value: "headset", label: "Headset" },
  { value: "battery", label: "Battery" },
  { value: "other", label: "Other" },
];
export const componentKindLabel = (k: ComponentKind) => COMPONENT_KINDS.find((c) => c.value === k)?.label ?? k;

export const STATUS_LABEL: Record<TaskStatus, string> = {
  ok: "OK", soon: "Soon", due: "Due", overdue: "Overdue", inactive: "Inactive",
};

// ---- ride type ⇄ sport ----

const SPORT_OF: Record<RideType, Sport> = {
  indoor: "indoorCycling", road: "cycling", gravel: "gravelCycling", mtb: "mountainBiking",
};

export const sportOfRideType = (t: RideType): Sport => SPORT_OF[t];

/** The ride type of a cycling sport, else null. */
export function rideTypeOfSport(s: Sport): RideType | null {
  for (const t of Object.keys(SPORT_OF) as RideType[]) if (SPORT_OF[t] === s) return t;
  return null;
}

/** Indoor, road, gravel and MTB rides: the ones a bike can be set on. */
export const isCycling = (s: Sport) => rideTypeOfSport(s) !== null;

// ---- units and amounts ----

/** km → the display unit. */
export const kmTo = (km: number, u: Units) => (u === "mi" ? km / KM_PER_MI : km);
/** Display unit → km. */
export const kmFrom = (v: number, u: Units) => (u === "mi" ? v * KM_PER_MI : v);
export const distUnit = (u: Units) => (u === "mi" ? "mi" : "km");

/** A number for wear figures: one decimal below 10, else whole (no grouping). */
function fig(v: number): string {
  if (!Number.isFinite(v)) return "—";
  const a = Math.abs(v);
  if (a > 0 && a < 10 && Math.round(a * 10) % 10 !== 0) return v.toFixed(1);
  return String(Math.round(v));
}

/** "1234 km" / "767 mi". */
export const distText = (km: number, u: Units) => `${fig(kmTo(km, u))} ${distUnit(u)}`;
export const hoursText = (h: number) => `${fig(h)} h`;

/** The suffix of an interval unit, for "312 / 300 km". */
export function unitSuffix(unit: IntervalUnit, u: Units, n = 2): string {
  switch (unit) {
    case "km": return distUnit(u);
    case "hours": return "h";
    case "days": return n === 1 ? "day" : "days";
    case "daysUsed": return n === 1 ? "ride day" : "ride days";
  }
}

export const UNIT_OPTIONS: { value: IntervalUnit; label: string }[] = [
  { value: "km", label: "Distance" },
  { value: "hours", label: "Hours" },
  { value: "days", label: "Days" },
  { value: "daysUsed", label: "Ride days" },
];

/** An amount in an interval unit, converted for display (km → mi). */
export const unitValue = (v: number, unit: IntervalUnit, u: Units) => (unit === "km" ? kmTo(v, u) : v);
/** Back from the display unit. */
export const unitValueFrom = (v: number, unit: IntervalUnit, u: Units) => (unit === "km" ? kmFrom(v, u) : v);

/** "300 km", "40 h", "180 days", "1 ride day". */
export function amountText(v: number, unit: IntervalUnit, u: Units): string {
  const x = unitValue(v, unit, u);
  const s = unit === "days" || unit === "daysUsed" ? String(Math.floor(x + 1e-9)) : fig(x);
  return `${s} ${unitSuffix(unit, u, Number(s))}`;
}

/** "312 / 300 km". */
export function progressText(t: Pick<TaskView, "used" | "interval">, u: Units): string {
  const used = unitValue(t.used, t.interval.unit, u);
  const usedS = t.interval.unit === "days" || t.interval.unit === "daysUsed" ? String(Math.floor(used + 1e-9)) : fig(used);
  return `${usedS} / ${amountText(t.interval.value, t.interval.unit, u)}`;
}

/** "88 km left", "12 km over", "due now". */
export function remainingText(t: Pick<TaskView, "remaining" | "interval">, u: Units): string {
  const r = t.remaining;
  if (Math.abs(unitValue(r, t.interval.unit, u)) < 0.05) return "due now";
  return r > 0 ? `${amountText(r, t.interval.unit, u)} left` : `${amountText(-r, t.interval.unit, u)} over`;
}

/** Bar width in % (clamped to 0–100). */
export const barPct = (progress: number) => Math.max(0, Math.min(100, (Number.isFinite(progress) ? progress : 0) * 100));

// ---- dates ----

/** Local day of an instant. */
export const dayOfMs = (ms: number) => dayOf(ms);

/**
 * The instant for a picked day: now for today (or a future day), else that day's local noon,
 * so a ride earlier that morning is not counted twice and the day count stays whole.
 */
export function msOfDay(day: Day, now: number = Date.now()): number {
  if (day >= dayOf(now)) return now;
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d, 12).getTime();
}

// ---- parents and trees ----

export const parentKey = (p: Parent | null) => (!p ? "" : "bike" in p ? `b:${p.bike}` : `c:${p.component}`);
export const sameParent = (a: Parent | null, b: Parent | null) => parentKey(a) === parentKey(b);
export const parentOfKey = (k: string): Parent | null =>
  k.startsWith("b:") ? { bike: k.slice(2) } : k.startsWith("c:") ? { component: k.slice(2) } : null;

/** Name of a bike or component parent ("?" when unknown). */
export function parentName(p: Parent | null, o: Pick<GearOverview, "bikes" | "components">): string {
  if (!p) return "Spare";
  if ("bike" in p) return o.bikes.find((b) => b.id === p.bike)?.name ?? "Deleted bike";
  const c = o.components.find((x) => x.id === p.component);
  return c ? (c.path ? `${c.path} › ${c.name}` : c.name) : "Deleted component";
}

export interface TreeRow { c: ComponentView; depth: number }

/** The components installed now under `root`, depth first (siblings keep the input order). */
export function componentTree(components: ComponentView[], root: Parent): TreeRow[] {
  const out: TreeRow[] = [];
  const seen = new Set<string>();
  const walk = (p: Parent, depth: number) => {
    for (const c of components) {
      if (c.retiredAt != null || seen.has(c.id) || !sameParent(c.parent, p)) continue;
      seen.add(c.id);
      out.push({ c, depth });
      walk({ component: c.id }, depth + 1);
    }
  };
  walk(root, 0);
  return out;
}

/** `id` and every component below it now (a component can't move inside these). */
export function subtreeIds(components: ComponentView[], id: string): Set<string> {
  return new Set([id, ...componentTree(components, { component: id }).map((r) => r.c.id)]);
}

/** Live tasks on a target, most worn first (the overview order). */
export const tasksOf = (tasks: TaskView[], target: Parent) => tasks.filter((t) => sameParent(t.target, target));

/** The most worn active task of a target, or null. */
export function worstTask(tasks: TaskView[], target: Parent): TaskView | null {
  let w: TaskView | null = null;
  for (const t of tasksOf(tasks, target)) if (t.status !== "inactive" && (!w || t.progress > w.progress)) w = t;
  return w;
}

/** "Default for Indoor, Road", or "". */
export const defaultsText = (types: RideType[]) =>
  types.length ? `Default for ${RIDE_TYPES.filter((r) => types.includes(r.value)).map((r) => r.label).join(", ")}` : "";

/** Did the default-for entries change (ride types or dates)? */
export function defaultsChanged(a: BikeDefault[], b: BikeDefault[]): boolean {
  const key = (d: BikeDefault[]) => [...d].map((x) => `${x.rideType}@${x.from}`).sort().join(",");
  return key(a) !== key(b);
}

/** "12 past road rides since 3 Mar 2026" (earliest `from` of the defaults). */
export function backfillText(n: number, defaults: BikeDefault[]): string {
  const types = RIDE_TYPES.filter((r) => defaults.some((d) => d.rideType === r.value)).map((r) =>
    r.value === "mtb" ? "MTB" : r.label.toLowerCase());
  const from = defaults.map((d) => d.from).sort()[0];
  const kind = types.length ? `${types.join(" / ")} ` : "";
  return `${n} past ${kind}ride${n === 1 ? "" : "s"}${from ? ` since ${dayText(from)}` : ""}`;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** "3 Mar 2026". */
export function dayText(day: Day): string {
  const [y, m, d] = day.split("-").map(Number);
  return `${d} ${MONTHS[m - 1]} ${y}`;
}

/** Clamp a typed start value: finite and ≥ 0. */
export const nonNeg = (v: number) => (Number.isFinite(v) && v > 0 ? v : 0);
