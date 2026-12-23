// Strength sessions of the plan (D-63): what one holds, mirroring `velo_core::strength`, and how it reads.
import { invoke } from "@tauri-apps/api/core";
import { tzOffsetMin } from "./analytics";
import { isCycling } from "./wear";
import type { ActivityBrief, PlannedSession } from "./plan";

export type StrengthSession = "legs" | "shortLegs" | "coreA" | "coreB";
export type Work = { reps: number } | { seconds: number };
export interface PlannedExercise {
  /** Garmin's `CATEGORY/NAME`. */
  exercise: string;
  label: string;
  cue: string;
  sets: number;
  /** For one side when `perSide`. */
  work: Work;
  perSide: boolean;
  /** Rest after each set (s). */
  restS: number;
}
/** The rider's word on a done session. */
export type Feedback = "tooHard" | "tooEasy";

export const isStrength = (s: Pick<PlannedSession, "kind">): boolean => s.kind.type === "strength";

/** "45 s", "1:15". */
const restText = (s: number) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`);

/** "3 × 8 each side", "20 s". */
function doseText(e: PlannedExercise): string {
  const work = "reps" in e.work ? `${e.work.reps}` : `${e.work.seconds} s`;
  return `${e.sets > 1 ? `${e.sets} × ` : ""}${work}${e.perSide ? " each side" : ""}`;
}

/** "3 × 8, rest 1:15". */
export const doseLine = (e: PlannedExercise): string =>
  `${doseText(e)}${e.sets > 1 && e.restS > 0 ? `, rest ${restText(e.restS)}` : ""}`;

/** The activities that can count for a session: strength workouts for strength, rides for the rest (as Rust's matching). */
export const countable = (s: Pick<PlannedSession, "kind">, activities: ActivityBrief[]): ActivityBrief[] =>
  activities.filter((a) => (isStrength(s) ? a.sport === "strength" : isCycling(a.sport)));

/** "Too hard" / "Too easy" on a done session; null clears it. The next ones follow. */
export const sessionFeedback = (id: string, feedback: Feedback | null, tz: number = tzOffsetMin()) =>
  invoke<PlannedSession>("session_feedback", { id, feedback, tzOffsetMin: tz });
