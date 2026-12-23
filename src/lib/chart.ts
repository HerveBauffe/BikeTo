// Workout chart geometry (pure, tested). Powers are fractions of FTP.
import type { ChartSegment } from "./ride";

/**
 * The power-zone table (D-29). Rust owns it (`velo_core::zones`) and sends it in
 * `AllSettings.zones`; this copy serves first paint and tests, and `zones.test.ts` checks it
 * against the Rust source. `max` is the upper bound as a fraction of FTP, **inclusive**
 * (0.55 is Z1). Colours stay here, keyed by zone index.
 */
export interface PowerZoneDef { name: string; label: string; max: number; color: string }
export const ZONES: PowerZoneDef[] = [
  // One palette app-wide (D-29, D-31): grey, teal, yellow, orange, red, purple.
  { name: "Z1", label: "Recovery", max: 0.55, color: "#8a8a84" },
  { name: "Z2", label: "Endurance", max: 0.75, color: "#5bb8a0" },
  { name: "Z3", label: "Tempo", max: 0.9, color: "#e8c25a" },
  { name: "Z4", label: "Threshold", max: 1.05, color: "#e8875a" },
  { name: "Z5", label: "VO2max", max: 1.2, color: "#e0504a" },
  { name: "Z6", label: "Anaerobic", max: Infinity, color: "#b583e0" },
];

/** Sweet-spot band `[lo, hi]` (lo exclusive, hi inclusive: 88–94 %), for library categories. */
export const SWEET_SPOT: [number, number] = [0.87, 0.94];
/** Sweet spot: Z3 yellow, slightly deeper. */
export const SWEET_SPOT_COLOR = "#d9a93f";

/** The table as Rust sends it (`settings.rs` `ZoneTable`). */
export interface ZoneTable { limits: number[]; names: string[]; sweetSpot: [number, number] }

/** Upper bounds of Z1–Z5 (the open Z6 left out). */
export const zoneLimits = () => ZONES.slice(0, -1).map((z) => z.max);

/** Replaces the default limits and names with the ones from Rust. Ignored when malformed. */
export function applyZoneTable(t: ZoneTable | null | undefined): boolean {
  if (!t || t.limits?.length !== ZONES.length - 1 || t.names?.length !== ZONES.length) return false;
  t.limits.forEach((max, i) => (ZONES[i].max = max));
  t.names.forEach((label, i) => (ZONES[i].label = label));
  if (t.sweetSpot?.length === 2) SWEET_SPOT.splice(0, 2, t.sweetSpot[0], t.sweetSpot[1]);
  return true;
}

export const FREE_RIDE_COLOR = "#5b6170";

/** Zone index (0–5) of a power, upper bounds inclusive like Rust (1e-9 tolerance). */
export function zoneIndex(power: number): number {
  const i = ZONES.findIndex((z) => power <= z.max + 1e-9);
  return i < 0 ? ZONES.length - 1 : i;
}

/** The watts of zone `i` at that FTP ("138–187 W"), upper bounds inclusive; undefined without an FTP. */
export function wattRange(i: number, ftpW: number | null | undefined): string | undefined {
  if (!ftpW) return undefined;
  const top = (k: number) => Math.floor(ZONES[k].max * ftpW + 1e-9);
  if (i === 0) return `up to ${top(0)} W`;
  return i === ZONES.length - 1 ? `over ${top(i - 1)} W` : `${top(i - 1) + 1}–${top(i)} W`;
}

export function zoneColor(power: number | null): string {
  return power == null ? FREE_RIDE_COLOR : ZONES[zoneIndex(power)].color;
}

/** Fraction of FTP drawn for segments without a target. */
export const FREE_RIDE_LEVEL = 0.5;
/** Height used for max-effort segments (also their colour). */
export const MAX_EFFORT_LEVEL = 1.5;

export interface Box { width: number; height: number; padTop?: number }
export interface View { t0: number; t1: number; pMax: number }

export const timeToX = (t: number, v: View, b: Box) =>
  v.t1 <= v.t0 ? 0 : ((t - v.t0) / (v.t1 - v.t0)) * b.width;

export const powerToY = (p: number, v: View, b: Box) => {
  const top = b.padTop ?? 0;
  const h = b.height - top;
  return top + h - (Math.max(0, Math.min(p, v.pMax)) / v.pMax) * h;
};

/** Levels drawn at a segment's start and end. */
export function segmentLevels(s: ChartSegment): [number, number] {
  if (s.kind === "maxEffort") return [MAX_EFFORT_LEVEL, MAX_EFFORT_LEVEL];
  if (s.powerStart == null) return [FREE_RIDE_LEVEL, FREE_RIDE_LEVEL];
  return [s.powerStart, s.powerEnd ?? s.powerStart];
}

/** Top of the power axis: 120 % FTP at least, else 8 % above the highest segment. */
export function powerMax(segments: ChartSegment[], extra: number[] = []): number {
  const top = Math.max(0, ...segments.flatMap(segmentLevels), ...extra);
  return Math.max(1.2, top * 1.08);
}

export interface Shape { points: string; color: string; index: number }

/** One filled polygon per visible segment, coloured by its mean power's zone. */
export function segmentShapes(segments: ChartSegment[], v: View, b: Box): Shape[] {
  const shapes: Shape[] = [];
  const f = (n: number) => n.toFixed(1);
  segments.forEach((s, index) => {
    const end = s.startS + s.durationS;
    if (end <= v.t0 || s.startS >= v.t1 || s.durationS <= 0) return;
    const [p0, p1] = segmentLevels(s);
    const x0 = timeToX(s.startS, v, b);
    const x1 = timeToX(end, v, b);
    const yb = b.height;
    const color =
      s.kind === "maxEffort" ? ZONES[5].color : s.powerStart == null ? FREE_RIDE_COLOR : zoneColor((p0 + p1) / 2);
    shapes.push({
      points: `${f(x0)},${f(yb)} ${f(x0)},${f(powerToY(p0, v, b))} ${f(x1)},${f(powerToY(p1, v, b))} ${f(x1)},${f(yb)}`,
      color,
      index,
    });
  });
  return shapes;
}

export interface TracePoint { t: number; w: number }

/** SVG polyline points for the actual power trace (watts scaled by FTP). */
export function tracePoints(trace: TracePoint[], ftpW: number, v: View, b: Box): string {
  if (ftpW <= 0) return "";
  return trace
    .filter((p) => p.t >= v.t0 && p.t <= v.t1)
    .map((p) => `${timeToX(p.t, v, b).toFixed(1)},${powerToY(p.w / ftpW, v, b).toFixed(1)}`)
    .join(" ");
}

/** A program with no targets at all (free ride: one 4 h `freeRide` segment). */
export const isOpenEnded = (segments: ChartSegment[]) =>
  segments.length === 0 || segments.every((s) => s.kind === "freeRide");

/** Time window: the whole workout, or a rolling window for free rides. */
export function timeWindow(durationS: number, elapsedS: number, openEnded: boolean, rollingS = 600): [number, number] {
  if (!openEnded && durationS > 0) return [0, durationS];
  const t1 = Math.max(rollingS, elapsedS + 30);
  return [t1 - rollingS, t1];
}

/**
 * View of a static workout profile (library cards and detail): the whole workout, power axis
 * from 0 to `powerMax`. `fixedMax` gives every card at least the same scale so profiles compare
 * at a glance.
 */
export function profileView(segments: ChartSegment[], durationS: number, fixedMax?: number): View {
  const t1 = durationS > 0 ? durationS : Math.max(0, ...segments.map((s) => s.startS + s.durationS));
  return { t0: 0, t1, pMax: Math.max(fixedMax ?? 0, powerMax(segments)) };
}

export type RoundShape = Shape & { stroke: number };

/** Shapes of a static profile (see `profileView`). */
export function profileShapes(segments: ChartSegment[], durationS: number, b: Box, fixedMax?: number): RoundShape[] {
  const v = profileView(segments, durationS, fixedMax);
  if (v.t1 <= 0 || b.width <= 0 || b.height <= 0) return [];
  return roundShapes(segmentShapes(segments, v, b), b);
}

/** Blocks with rounded corners and a small gap: each is drawn as its polygon plus a round-joined
 *  stroke of its own colour, `stroke` px wide. */
export function roundShapes(shapes: Shape[], b: Box): RoundShape[] {
  return shapes.map((s) => {
    const p = s.points.split(" ").map((q) => q.split(",").map(Number));
    const w = p[3][0] - p[0][0];
    const inset = Math.min(2.5, Math.max(0, (w - 1) / 2));
    const stroke = Math.max(0, 2 * inset - Math.min(2, w / 4));
    const x = [p[0][0] + inset, p[3][0] - inset];
    const bottom = b.height - stroke / 2;
    const y = [p[1][1], p[2][1]].map((t) => Math.min(bottom, t + stroke / 2));
    const f = (n: number) => n.toFixed(1);
    return { ...s, stroke, points: `${f(x[0])},${f(bottom)} ${f(x[0])},${f(y[0])} ${f(x[1])},${f(y[1])} ${f(x[1])},${f(bottom)}` };
  });
}
