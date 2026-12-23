// Upcoming-steps panel of the ride screen (pure, tested). Steps come from RideInfo.steps,
// one per segment, so RideState.segmentIndex is the current step.
import { clock } from "./format";
import { FREE_RIDE_COLOR, ZONES, zoneColor } from "./chart";
import type { ChartSegment, Step, StepTarget } from "./ride";
import { blockName } from "./segmentInfo";

/** Step length: "45 s", "3 min", "1 min 30 s", "1 h 05" (rounded to the minute past an hour). */
export function stepDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} s`;
  if (s < 3600) {
    const m = Math.floor(s / 60);
    return s % 60 ? `${m} min ${s % 60} s` : `${m} min`;
  }
  const m = Math.round(s / 60);
  return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}`;
}

/** "8 min", "45 s", and "1:30" where the words would be too long. */
export const stepLength = (s: number): string => (s > 60 && s < 3600 && s % 60 ? clock(s) : stepDuration(s));

/** Target watts for a fraction of FTP at the current intensity, to 1 W. */
export const stepWatts = (fraction: number, ftpW: number, intensityPct: number): number =>
  Math.round((fraction * ftpW * intensityPct) / 100);

/** The target part of a step: "274 W", "To 220 W" for a ramp, "free ride", "all-out". */
export function stepTarget(step: Step, ftpW: number, intensityPct: number): string {
  const t = step.target;
  switch (t.kind) {
    case "steady":
      return `${stepWatts(t.power, ftpW, intensityPct)} W`;
    case "ramp": {
      const a = stepWatts(t.from, ftpW, intensityPct);
      const b = stepWatts(t.to, ftpW, intensityPct);
      return a === b ? `${a} W` : `To ${b} W`;
    }
    case "freeRide":
      return "free ride";
    case "maxEffort":
      return "all-out";
  }
}

/** Zone colour of a step, as the workout chart colours its segment. */
export function stepColor(step: Step): string {
  const t = step.target;
  switch (t.kind) {
    case "steady":
      return zoneColor(t.power);
    case "ramp":
      return zoneColor((t.from + t.to) / 2);
    case "freeRide":
      return FREE_RIDE_COLOR;
    case "maxEffort":
      return ZONES[5].color;
  }
}

export interface StepGroup {
  /** Index of the first step. */
  start: number;
  /** Steps in one round; 1 for a step on its own. */
  period: number;
  /** All the steps covered: whole rounds, then maybe part of one (a last recovery left out). */
  length: number;
}

/** Longest round looked for. */
const MAX_PERIOD = 12;

/** The steps with each repeated sequence folded into one group (the shortest round that repeats).
 *  Found by comparing steps, so a repeat written out step by step is folded too. */
export function groupSteps(steps: Step[]): StepGroup[] {
  const keys = steps.map((s) => JSON.stringify([s.durationS, s.target, s.cadence]));
  const out: StepGroup[] = [];
  for (let start = 0; start < keys.length; ) {
    let group: StepGroup = { start, period: 1, length: 1 };
    for (let p = 1; p <= MAX_PERIOD && start + 2 * p <= keys.length; p++) {
      let end = start + p;
      while (end < keys.length && keys[end] === keys[end - p]) end++;
      if (end - start >= 2 * p) {
        group = { start, period: p, length: end - start };
        break;
      }
    }
    out.push(group);
    start += group.length;
  }
  return out;
}

export interface StepRow {
  /** The step the row stands for now: the current round's, or the next one. */
  index: number;
  step: Step;
  state: "past" | "now" | "next";
  /** Which round, for a repeated step. */
  rep: { index: number; count: number } | null;
}

/** The rows of a group at step `current` (null: not started). A repeated step has one row, which
 *  moves on to its next round in place. */
export function groupRows(steps: Step[], g: StepGroup, current: number | null): StepRow[] {
  const at = (current ?? -1) - g.start;
  const round = Math.floor(at / g.period);
  return Array.from({ length: g.period }, (_, r) => {
    const count = Math.ceil((g.length - r) / g.period);
    // The round this row is in, or waits for (0-based).
    const k = at < 0 ? 0 : r < at % g.period ? round + 1 : round;
    const past = at >= g.length || k >= count;
    const shown = past ? count - 1 : k;
    const index = g.start + r + shown * g.period;
    return {
      index,
      step: steps[index],
      state: past ? "past" : index === current ? "now" : "next",
      rep: count > 1 || g.length > g.period ? { index: shown + 1, count } : null,
    };
  });
}

const segmentTarget = (s: ChartSegment): StepTarget =>
  s.kind === "maxEffort" ? { kind: "maxEffort" }
    : s.powerStart == null ? { kind: "freeRide" }
      : s.powerEnd == null || Math.abs(s.powerEnd - s.powerStart) < 0.005 ? { kind: "steady", power: s.powerStart }
        : { kind: "ramp", from: s.powerStart, to: s.powerEnd };

export interface WorkoutPart { name: string; durationS: number; power: string; color: string }

/** A workout in a few lines, a repeated block once: "Threshold, 4 times", 8 min, "245 W". */
export function workoutParts(segments: ChartSegment[], ftpW: number): WorkoutPart[] {
  const steps = segments.map((s) => ({ startS: s.startS, durationS: s.durationS, target: segmentTarget(s), cadence: s.cadence, rep: null }));
  return groupSteps(steps).flatMap((g) =>
    groupRows(steps, g, null).map(({ index, step, rep }) => {
      const t = step.target;
      return {
        name: [blockName(segments[index]), rep && rep.count > 1 ? `${rep.count} times` : "", step.cadence ? `${step.cadence} rpm` : ""].filter(Boolean).join(", "),
        durationS: step.durationS,
        power: t.kind === "ramp" ? `${stepWatts(t.from, ftpW, 100)} to ${stepWatts(t.to, ftpW, 100)} W` : t.kind === "steady" ? stepTarget(step, ftpW, 100) : "",
        color: stepColor(step),
      };
    }),
  );
}
