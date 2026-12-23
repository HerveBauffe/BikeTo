// Settings: typed wrappers for the settings commands (`src-tauri/src/settings.rs`)
// and the pure helpers behind the Settings page: zones, units and the button remap (tested).
import { invoke } from "@tauri-apps/api/core";
import type { Button } from "./devices";
import { DEFAULT_BUTTON_BINDINGS, type Action } from "./input";
import { ZONES, zoneLimits, type ZoneTable } from "./chart";
import type { TrainingSettings } from "./training";
import { tzOffsetMin, type Goals } from "./analytics";

// ---- records and commands ----

export type Units = "km" | "mi";
export type Difficulty = "easy" | "medium" | "hard";

export interface Rider {
  ftpW: number;
  weightKg: number;
  maxHr: number | null;
  restingHr: number | null;
  birthYear: number | null;
  /** Lactate threshold HR (D-33, hrTSS); null = 0.9 × max HR. */
  lthrBpm: number | null;
}
/** `settings/rider`. */
export interface RiderSettings extends Rider {
  updatedAt: number;
  /** HR zone model (D-51); null/missing = the defaults (% HR reserve). */
  hrZones?: import("./hrZones").HrZoneModel | null;
}

/** `settings/preferences`. The ride fields reach the engine's `RideConfig`. */
export interface Preferences {
  updatedAt: number;
  softStart: boolean;
  softStartRpm: number;
  antiStall: boolean;
  autoPause: boolean;
  autoStart: boolean;
  intensityStepPct: number;
  shiftDifficulty: Difficulty;
  units: Units;
  /** Beeps before each step on the phone, and an alert when the trainer drops. */
  rideSounds: boolean;
  /** The phone's screen stays on during a ride. */
  keepScreenOn: boolean;
}

/** Same values as `Preferences::default()` in Rust (= `RideConfig::default()`, D-21). */
export const DEFAULT_PREFERENCES: Preferences = {
  updatedAt: 0,
  softStart: true,
  softStartRpm: 50,
  antiStall: true,
  autoPause: true,
  autoStart: true,
  intensityStepPct: 5,
  shiftDifficulty: "medium",
  units: "km",
  rideSounds: true,
  keepScreenOn: true,
};

/** Stored remap (D-27): only the `ride` table exists (button → action); missing = the defaults.
 *  An old record may still carry a `nav` table: Rust drops it. */
export type StoredButtons = { ride?: Record<string, string> };
/** `settings/controls`. */
export interface Controls { updatedAt: number; buttons: StoredButtons }

export interface AllSettings {
  rider: RiderSettings | null;
  preferences: Preferences;
  controls: Controls | null;
  /** The power-zone table (D-29, `settings.rs` `ZoneTable`). */
  zones: ZoneTable;
  /** `settings/training` (D-32), null until the rider sets it. */
  training: TrainingSettings | null;
  /** `settings/goals` (D-33), null until set (`goals_set` in analytics.ts). */
  goals: Goals | null;
  /** Accepted `[min, max]` of FTP, max HR and LTHR (Rust `Metric::range`): the one table. */
  thresholdRanges: Record<"ftp" | "maxHr" | "lthr", [number, number]>;
}
export interface StorageInfo { counts: Record<string, number>; path: string }

export const getAll = () => invoke<AllSettings>("settings_all");
/** FTP, max HR and LTHR become history entries dated `from` (default today, D-50); the rest is undated. */
export const setRider = (rider: Rider, from: string | null = null, source: "manual" | "garmin" | "ftpTest" | null = null) =>
  invoke<RiderSettings>("rider_set", { rider, from, source, tzOffsetMin: tzOffsetMin() });
export const setPreferences = (preferences: Preferences) => invoke<Preferences>("preferences_set", { preferences });
export const setControls = (buttons: StoredButtons) => invoke<Controls>("controls_set", { buttons });
export const storageInfo = () => invoke<StorageInfo>("storage_info");

// ---- zones ----


export interface Zone {
  name: string;
  label: string;
  /** Range in % (of FTP or of max HR); `hiPct` null for the open top zone. */
  loPct: number;
  hiPct: number | null;
  /** Range in watts or bpm; `hi` null for the open top zone. */
  lo: number;
  hi: number | null;
  /** Same soft colours as the ride chart (`chart.ts` ZONES). */
  color: string;
}

/** Zone i spans edges[i]..edges[i+1] (fractions of `ref`); a null last edge is open-ended.
 *  Ranges don't overlap: each zone starts 1 above the previous zone's top. */
function zonesFrom(edges: (number | null)[], ref: number, names: string[]): Zone[] {
  return names.map((label, i) => {
    const loF = edges[i] ?? 0;
    const hiF = edges[i + 1] ?? null;
    return {
      name: `Z${i + 1}`,
      label,
      loPct: Math.round(loF * 100),
      hiPct: hiF == null ? null : Math.round(hiF * 100),
      lo: Math.round(loF * ref) + (i === 0 ? 0 : 1),
      hi: hiF == null ? null : Math.round(hiF * ref),
      color: ZONES[i].color,
    };
  });
}

/** Power zones 1–6 from FTP with the shared table (D-29, chart.ts `ZONES`): Z1 up to 55 %,
 *  …, Z6 above 120 %. `limits` = upper bounds of Z1–Z5 (inclusive). */
export function powerZones(ftpW: number, limits: number[] = zoneLimits()): Zone[] {
  return zonesFrom([0, ...limits.slice(0, ZONES.length - 1), null], ftpW, ZONES.map((z) => z.label));
}

/** W/kg with two decimals, or a dash. */
export const wPerKg = (ftpW: number, weightKg: number): string =>
  ftpW > 0 && weightKg > 0 ? (ftpW / weightKg).toFixed(2) : "—";

// ---- units ----

export const KM_PER_MI = 1.609344;
export const distanceUnit = (u: Units) => (u === "mi" ? "mi" : "km");
export const speedUnit = (u: Units) => (u === "mi" ? "mph" : "km/h");

/** Metres → km or miles, one decimal, or a dash. */
export function distance(m: number | null | undefined, u: Units): string {
  if (m == null || !Number.isFinite(m)) return "—";
  const km = m / 1000;
  return (u === "mi" ? km / KM_PER_MI : km).toFixed(1);
}

/** km/h → km/h or mph, or a dash. */
export function speed(kmh: number | null | undefined, u: Units, digits = 1): string {
  if (kmh == null || !Number.isFinite(kmh)) return "—";
  return (u === "mi" ? kmh / KM_PER_MI : kmh).toFixed(digits);
}

// ---- controller button remap (during a ride only, D-36) ----

/** Zwift Ride buttons, in the order the remap table shows them. */
export const BUTTONS: { button: Button; label: string; where: string }[] = [
  { button: "up", label: "D-pad up", where: "left controller" },
  { button: "down", label: "D-pad down", where: "left controller" },
  { button: "left", label: "D-pad left", where: "left controller" },
  { button: "right", label: "D-pad right", where: "left controller" },
  { button: "shiftDown", label: "Shift down", where: "left shifters" },
  { button: "onOff", label: "On/off", where: "left side button" },
  { button: "a", label: "A", where: "right controller" },
  { button: "b", label: "B", where: "right controller" },
  { button: "y", label: "Y", where: "right controller" },
  { button: "z", label: "Z", where: "right controller" },
  { button: "shiftUp", label: "Shift up", where: "right shifters" },
  { button: "powerUp", label: "Power-up", where: "right side button" },
];
const BUTTON_IDS = new Set<string>(BUTTONS.map((b) => b.button));

/** Actions offered per button, in cycling order (`null` = the button does nothing). */
export const ACTIONS: { action: Action | null; label: string }[] = [
  { action: "playPause", label: "Play / pause" },
  { action: "menu", label: "Ride menu" },
  { action: "skipForward", label: "Next step" },
  { action: "skipBack", label: "Previous step" },
  { action: "seekForward", label: "Forward 1 min" },
  { action: "seekBack", label: "Back 1 min" },
  { action: "intensityUp", label: "Harder (intensity step)" },
  { action: "intensityDown", label: "Easier (intensity step)" },
  { action: "shiftUp", label: "Shift up (+1 % in ERG)" },
  { action: "shiftDown", label: "Shift down (−1 % in ERG)" },
  { action: null, label: "Nothing" },
];

/** Actions that must keep at least one button, so the ride menu can always be opened. */
export const REQUIRED: Action[] = ["menu"];

export type ButtonTable = Partial<Record<Button, Action>>;

export const actionLabel = (a: Action | null | undefined): string =>
  ACTIONS.find((x) => x.action === (a ?? null))?.label ?? String(a);

/** Next (dir 1) or previous (dir −1) action in the list, wrapping around. */
export function cycleAction(current: Action | null | undefined, dir: 1 | -1): Action | null {
  const i = ACTIONS.findIndex((x) => x.action === (current ?? null));
  const n = ACTIONS.length;
  return ACTIONS[(((i < 0 ? 0 : i) + dir) % n + n) % n].action;
}

/** The table with one button changed (`null` unbinds it). */
export function withBinding(table: ButtonTable, button: Button, action: Action | null): ButtonTable {
  const next = { ...table };
  if (action) next[button] = action;
  else delete next[button];
  return next;
}

/** Required actions that no button triggers in this table. */
export const missingRequired = (table: ButtonTable): Action[] =>
  REQUIRED.filter((a) => !Object.values(table).includes(a));

/** Buttons whose action differs between two tables (unbound = no action). */
export const changedButtons = (saved: ButtonTable, draft: ButtonTable): Button[] =>
  BUTTONS.map((b) => b.button).filter((b) => (saved[b] ?? null) !== (draft[b] ?? null));

/** Number of pending button changes. */
export const pendingCount = (saved: ButtonTable, draft: ButtonTable): number => changedButtons(saved, draft).length;

/** Why a remap would leave the ride menu unreachable, as a sentence for the UI, or null when it is usable. */
export function remapProblem(draft: ButtonTable): string | null {
  const missing = missingRequired(draft);
  return missing.length
    ? `The controller would not be usable during a ride: no button for “${missing.map((a) => actionLabel(a)).join("”, “")}”.`
    : null;
}

const sameTable = (a: ButtonTable, b: ButtonTable) => {
  const ka = Object.keys(a).filter((k) => a[k as Button]);
  const kb = Object.keys(b).filter((k) => b[k as Button]);
  return ka.length === kb.length && ka.every((k) => a[k as Button] === b[k as Button]);
};
export const isDefaultTable = (table: ButtonTable) => sameTable(table, DEFAULT_BUTTON_BINDINGS);

/** Copy of the default table. */
export const defaultTable = (): ButtonTable => ({ ...DEFAULT_BUTTON_BINDINGS });

/**
 * Table to use from a stored remap: unknown buttons or actions are dropped, and a table that
 * would lose a required action (e.g. a bad sync) falls back to the defaults. A stored `nav`
 * table (older versions) is ignored.
 */
export function resolveBindings(stored: StoredButtons | null | undefined): ButtonTable {
  const s = stored?.ride;
  if (!s || typeof s !== "object") return defaultTable();
  const allowed = new Set(ACTIONS.map((x) => x.action).filter(Boolean));
  const table: ButtonTable = {};
  for (const [b, a] of Object.entries(s)) {
    if (BUTTON_IDS.has(b) && allowed.has(a as Action)) table[b as Button] = a as Action;
  }
  return missingRequired(table).length === 0 ? table : defaultTable();
}

/** What to store: nothing when the table is the default. */
export function toStored(table: ButtonTable): StoredButtons {
  return isDefaultTable(table) ? {} : { ride: { ...table } as Record<string, string> };
}
