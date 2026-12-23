// Pure helpers behind the zone bar (Settings › You): turning a drag position into a whole bpm,
// keeping the boundaries ordered, and storing a dragged bpm as a fraction of the method's base
// (D-51). The bar component only draws and forwards pointer and key events.
import {
  bpmAt, bpmBounds, fractionAt, limitsProblem, sameModel, type HrAnchors, type HrZoneModel,
} from "./hrZones";

/** Fractions are kept to four decimals: well under 0.01 bpm of error on any base. */
const FRACTION_DIGITS = 4;
const roundFraction = (f: number) => Number(f.toFixed(FRACTION_DIGITS));

/** What a bar shows: the bpm (or watts) scale it spans from its left to its right edge. */
export interface Domain { lo: number; hi: number }

/** A drag position (`x` px inside a track `width` px wide) as a whole value on the domain. */
export function xToValue(x: number, width: number, d: Domain): number {
  if (!(width > 0)) return Math.round(d.lo);
  const t = Math.min(1, Math.max(0, x / width));
  return Math.round(d.lo + t * (d.hi - d.lo));
}

/** Where a value sits on the track, 0–100 %. */
export function valueToPct(v: number, d: Domain): number {
  return d.hi > d.lo ? Math.min(100, Math.max(0, ((v - d.lo) / (d.hi - d.lo)) * 100)) : 0;
}

/** The scale of an HR bar: from Z1's start (half the base) to a little above max HR or Z4's top. */
export function hrDomain(m: HrZoneModel, a: HrAnchors): Domain {
  const b = bpmBounds(m, a);
  const lo = Math.min(Math.round(bpmAt(m, 0.5, a)), b[0] - 10);
  const hi = Math.max(Math.round(a.max), b[3] + 10);
  return { lo, hi };
}

/** The bpm range one boundary may take: between its neighbours (1 bpm apart at least) and Rust's 20–125 % limits. */
export function boundaryRange(m: HrZoneModel, i: number, a: HrAnchors): [number, number] {
  const b = bpmBounds(m, a);
  const floor = Math.ceil(bpmAt(m, 0.2, a));
  const ceil = Math.floor(bpmAt(m, 1.25, a));
  const lo = i === 0 ? floor : b[i - 1] + 1;
  const hi = i === 3 ? ceil : b[i + 1] - 1;
  return [lo, hi];
}

/** `v` kept between its neighbours: pills never cross and stay at least 1 bpm apart. */
export function clampBoundary(v: number, lo: number, hi: number): number {
  return Math.round(Math.min(hi, Math.max(lo, v)));
}

/**
 * The model with boundary `i` (0 = Z1/Z2) moved to `bpm`: clamped, then stored as a fraction of the
 * base. The other limits keep their exact fractions. Moving back onto the bpm a boundary has in
 * `original` restores its exact fraction, so a drag there and back is no change.
 */
export function setBoundary(m: HrZoneModel, i: number, bpm: number, a: HrAnchors, original?: HrZoneModel): HrZoneModel {
  const [lo, hi] = boundaryRange(m, i, a);
  const v = clampBoundary(bpm, lo, hi);
  const limits = [...m.limits] as HrZoneModel["limits"];
  if (original && original.method === m.method && bpmBounds(original, a)[i] === v) limits[i] = original.limits[i];
  else if (bpmBounds(m, a)[i] !== v) limits[i] = roundFraction(fractionAt(m, v, a));
  return limitsProblem(limits) ? m : { ...m, limits };
}

/** Indices (0–3) of the boundaries whose bpm differs from the stored zones; all when the method changed. */
export function changedBoundaries(stored: HrZoneModel, draft: HrZoneModel, a: HrAnchors): number[] {
  const s = bpmBounds(stored, a);
  const d = bpmBounds(draft, a);
  return d.flatMap((v, i) => (stored.method !== draft.method || v !== s[i] ? [i] : []));
}

/** Whether the draft differs from what is stored (nothing is saved until it does and the rider confirms). */
export const draftDiffers = (stored: HrZoneModel, draft: HrZoneModel | null): boolean => !!draft && !sameModel(stored, draft);
