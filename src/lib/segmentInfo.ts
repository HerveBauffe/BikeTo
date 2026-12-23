// What a workout's blocks mean in watts (pure, tested): the hover tip of a profile block,
// the main-set line under a profile and its average/peak targets (D-49).
import type { ChartSegment } from "./ride";
import { ZONES, zoneIndex } from "./chart";

const watts = (p: number, ftpW: number) => Math.round(p * ftpW);

/** "15 min", "1 min 30", "45 s". */
export function blockDuration(s: number): string {
  const t = Math.max(0, Math.round(s));
  if (t < 60) return `${t} s`;
  const m = Math.floor(t / 60);
  const r = t % 60;
  if (m >= 60) {
    const h = Math.floor(m / 60);
    return `${h} h${m % 60 ? ` ${String(m % 60).padStart(2, "0")}` : ""}`;
  }
  return r ? `${m} min ${String(r).padStart(2, "0")}` : `${m} min`;
}

export interface SegmentTip {
  /** "166 W", "138 → 188 W", "Free ride", "All-out". */
  power: string;
  /** "Tempo, 15 min", "Warm-up, 10 min", "Threshold, 8 min, 2 of 4, 95 rpm". */
  detail: string;
}

/** What a block is: "Warm-up", "Recovery", "Threshold", "Free ride", "All-out". */
export function blockName(s: ChartSegment): string {
  if (s.kind === "maxEffort") return "All-out";
  if (s.kind === "warmup") return "Warm-up";
  if (s.kind === "cooldown") return "Cool-down";
  if (s.kind === "intervalOff") return "Recovery";
  return s.powerStart == null ? "Free ride" : ZONES[zoneIndex((s.powerStart + (s.powerEnd ?? s.powerStart)) / 2)].label;
}

/** The tip shown when hovering or tapping one block of a profile. */
export function segmentTip(s: ChartSegment, ftpW: number): SegmentTip {
  const parts: string[] = [];
  let power: string;
  if (s.kind === "maxEffort") {
    power = "All-out";
  } else if (s.powerStart == null) {
    power = "Free ride";
  } else {
    const a = s.powerStart;
    const b = s.powerEnd ?? a;
    power = Math.abs(a - b) < 0.005 ? `${watts(a, ftpW)} W` : `${watts(a, ftpW)} → ${watts(b, ftpW)} W`;
  }
  const mean = s.powerStart == null ? null : (s.powerStart + (s.powerEnd ?? s.powerStart)) / 2;
  if (s.kind !== "maxEffort" && (mean != null || s.kind === "warmup" || s.kind === "cooldown" || s.kind === "intervalOff")) parts.push(blockName(s));
  parts.push(blockDuration(s.durationS));
  if (s.rep && s.rep.count > 1) parts.push(`${s.rep.index} of ${s.rep.count}`);
  if (s.cadence) parts.push(`${s.cadence} rpm`);
  if (mean != null && s.kind !== "maxEffort") parts.splice(1, 0, `${Math.round(mean * 100)} %`);
  return { power, detail: parts.join(", ") };
}

/** "2 × 10 min @ 71 %, 256 W"; a ramp gets "138–188 W"; without a power, the text as is. */
export function mainSetLine(text: string, power: [number, number] | null, ftpW: number): string {
  if (!text || !power) return text;
  const [a, b] = power;
  const w = Math.abs(a - b) < 0.005 ? `${watts(a, ftpW)} W` : `${watts(Math.min(a, b), ftpW)}–${watts(Math.max(a, b), ftpW)} W`;
  return `${text}, ${w}`;
}

/** Time-weighted average target and the highest target, in watts (blocks without a target and max efforts left out); null without any target. */
export function targetStats(segments: ChartSegment[], ftpW: number): { avgW: number; peakW: number } | null {
  let t = 0;
  let work = 0;
  let peak = 0;
  for (const s of segments) {
    if (s.powerStart == null || s.kind === "maxEffort" || s.durationS <= 0) continue;
    const b = s.powerEnd ?? s.powerStart;
    t += s.durationS;
    work += s.durationS * (s.powerStart + b) / 2;
    peak = Math.max(peak, s.powerStart, b);
  }
  return t > 0 ? { avgW: watts(work / t, ftpW), peakW: watts(peak, ftpW) } : null;
}

/** Index of the segment under time `t` (s), or -1. */
export function segmentAt(segments: ChartSegment[], t: number): number {
  return segments.findIndex((s) => s.durationS > 0 && t >= s.startS && t < s.startS + s.durationS);
}
