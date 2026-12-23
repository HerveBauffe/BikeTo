// HR zone model (D-51), the frontend mirror of `crates/velo-core/src/hr_zones.rs`: five zones
// whose upper bounds (Z1–Z4) are fractions of the method's base. Default: % of heart-rate
// reserve (Karvonen). Rust is the source of truth and re-bins the activities; this module only
// shows the table and converts % ↔ bpm for the editor (tested against the same numbers).
import { invoke } from "@tauri-apps/api/core";
import { ZONES } from "./chart";
import { tzOffsetMin } from "./analytics";
import type { RiderSettings } from "./settings";
import type { Preview } from "./thresholds";

export type HrZoneMethod = "hrr" | "maxHr" | "lthr";
export interface HrZoneModel { method: HrZoneMethod; limits: [number, number, number, number] }
/** Resolved anchors (bpm), as `HrProfile::resolve` in Rust. */
export interface HrAnchors { max: number; resting: number; lthr: number }

export const DEFAULT_RESTING_HR = 60;
export const HR_ZONE_NAMES = ["Very light", "Light", "Moderate", "Hard", "Maximum"];

export const METHODS: { value: HrZoneMethod; label: string; base: string }[] = [
  { value: "hrr", label: "% HR reserve", base: "heart-rate reserve (max − resting)" },
  { value: "maxHr", label: "% max HR", base: "max heart rate" },
  { value: "lthr", label: "% LTHR", base: "threshold heart rate" },
];

export const defaultLimits = (m: HrZoneMethod): [number, number, number, number] =>
  m === "lthr" ? [0.81, 0.89, 0.93, 0.99] : [0.6, 0.7, 0.8, 0.9];
export const defaultModel = (m: HrZoneMethod = "hrr"): HrZoneModel => ({ method: m, limits: defaultLimits(m) });
export const isDefaultModel = (z: HrZoneModel): boolean => z.method === "hrr" && z.limits.every((l, i) => Math.abs(l - defaultLimits("hrr")[i]) < 1e-9);

/** Anchors from the rider's fields: max HR, else 208 − 0.7 × age; resting HR, else 60; LTHR, else 0.9 × max. Null when unusable. */
export function anchors(maxHr: number | null, restingHr: number | null, lthrBpm: number | null, birthYear: number | null, year: number): HrAnchors | null {
  let max: number;
  if (maxHr && maxHr > 0) max = maxHr;
  else if (birthYear && year - birthYear > 0) max = 208 - 0.7 * (year - birthYear);
  else return null;
  const resting = restingHr && restingHr > 0 ? restingHr : DEFAULT_RESTING_HR;
  const lthr = lthrBpm && lthrBpm > 0 ? lthrBpm : 0.9 * max;
  return max > resting && lthr > resting ? { max, resting, lthr } : null;
}

/** The bpm of fraction `f` of the method's base. */
export function bpmAt(m: HrZoneModel, f: number, a: HrAnchors): number {
  return m.method === "hrr" ? a.resting + f * (a.max - a.resting) : m.method === "maxHr" ? f * a.max : f * a.lthr;
}

/** The fraction of the base a bpm is (inverse of `bpmAt`). */
export function fractionAt(m: HrZoneModel, bpm: number, a: HrAnchors): number {
  return m.method === "hrr" ? (bpm - a.resting) / (a.max - a.resting) : m.method === "maxHr" ? bpm / a.max : bpm / a.lthr;
}

/** Upper bounds of Z1–Z4 in whole bpm (Rust `bpm_bounds`). */
export const bpmBounds = (m: HrZoneModel, a: HrAnchors): number[] => m.limits.map((f) => Math.max(0, Math.round(bpmAt(m, f, a))));

/** Why the limits are invalid, else null (same rule as Rust `validate`). */
export function limitsProblem(limits: number[]): string | null {
  if (limits.length !== 4 || limits.some((l) => !Number.isFinite(l) || l < 0.2 || l > 1.25)) return "Zone limits must be between 20 % and 125 %.";
  if (limits.some((l, i) => i > 0 && l <= limits[i - 1])) return "Zone limits must increase from Z1 to Z4.";
  return null;
}

export interface HrZoneRow { name: string; label: string; color: string; loPct: number; hiPct: number | null; lo: number | null; hi: number | null }

/** Z1–Z5 rows: % ranges always, bpm ranges when the anchors are known. Z1 is shown from 50 % of the base; Z5 is open-ended. */
export function hrZoneRows(m: HrZoneModel, a: HrAnchors | null): HrZoneRow[] {
  const bounds = a ? bpmBounds(m, a) : null;
  const start = 0.5;
  const edges = [start, ...m.limits];
  return HR_ZONE_NAMES.map((label, i) => ({
    name: `Z${i + 1}`,
    label,
    color: ZONES[i].color,
    loPct: Math.round(edges[i] * 100),
    hiPct: i < 4 ? Math.round(m.limits[i] * 100) : null,
    lo: bounds && a ? (i === 0 ? Math.round(bpmAt(m, start, a)) : bounds[i - 1] + 1) : null,
    hi: bounds && i < 4 ? bounds[i] : null,
  }));
}

export const setHrZones = (zones: HrZoneModel | null) => invoke<RiderSettings>("hr_zones_set", { zones, tzOffsetMin: tzOffsetMin() });
/** What storing `zones` would re-analyse (every activity with heart rate). */
export const previewHrZones = (zones: HrZoneModel | null) => invoke<Preview>("hr_zones_preview", { zones, tzOffsetMin: tzOffsetMin() });

/** Whether two models are the same zones. */
export const sameModel = (a: HrZoneModel, b: HrZoneModel): boolean => a.method === b.method && a.limits.every((l, i) => Math.abs(l - b.limits[i]) < 1e-9);
