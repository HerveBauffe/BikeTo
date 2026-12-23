// Typed wrappers around the workout editor commands.
// Types mirror src-tauri/src/editor.rs by hand: keep them in sync.
import { invoke } from "@tauri-apps/api/core";
import type { Category, Workout } from "./library";
import type { ChartSegment } from "./ride";

/** Live numbers and profile for the editor (same values as `WorkoutSummary`). */
export interface Preview {
  durationS: number;
  tss: number;
  if: number;
  /** Derived category. */
  category: Category;
  zoneS: number[];
  freeS: number;
  segments: ChartSegment[];
  /** One line for the main set ("2 × 10 min @ 71 %") and its target power ([start, end], fractions of FTP). */
  mainSet: string;
  mainSetPower: [number, number] | null;
  /** Why `workout_save` would refuse the blocks (the name is not checked), or null. */
  problem: string | null;
}

/** velo_core::generator::WorkoutKind (snake_case). */
export type WorkoutKind =
  | "recovery" | "endurance" | "tempo" | "sweet_spot" | "threshold" | "vo2max" | "anaerobic" | "mixed" | "openers";

export const WORKOUT_KINDS: { id: WorkoutKind; label: string }[] = [
  { id: "recovery", label: "Recovery" },
  { id: "endurance", label: "Endurance" },
  { id: "tempo", label: "Tempo" },
  { id: "sweet_spot", label: "Sweet spot" },
  { id: "threshold", label: "Threshold" },
  { id: "vo2max", label: "VO2max" },
  { id: "anaerobic", label: "Anaerobic" },
  { id: "mixed", label: "Mixed" },
  { id: "openers", label: "Openers" },
];

export const kindLabel = (k: WorkoutKind) => WORKOUT_KINDS.find((x) => x.id === k)?.label ?? k;

export interface GenRequest {
  /** A kind, or "auto" (pick for me; the result says which). */
  kind: WorkoutKind | "auto";
  /** 30–180, 15-minute steps. */
  durationMin: number;
  /** 1 (easy) … 5 (hard). */
  intensity: number;
  targetTss: number | null;
  /** Integer below 2^53; the same seed gives the same options. */
  seed: number;
}

export interface GenCard {
  formatId: string;
  workout: Workout;
  tss: number;
  /** False when a TSS target was given but missed by more than 10 %. */
  targetMet: boolean;
  /** Why this option suits the training profile (D-32); empty without a stored profile. */
  why: string;
  preview: Preview;
}

export interface GenResult {
  /** The resolved kind (the pick for "auto"); use it for swaps. */
  kind: WorkoutKind;
  options: GenCard[];
}

export const preview = (workout: Workout) => invoke<Preview>("workout_preview", { workout });
/** `workout_indoor_preview`: a workout as ridden in BikeTo (its indoor form, D-46). */
export interface IndoorPreview {
  /** The indoor form (what the ride plays). */
  workout: Workout;
  preview: Preview;
  /** "Warm-up · 10 min from 45 % (112 W) to 65 % (163 W)", "3 × 8 min at 95 % (238 W) / …" */
  steps: string[];
  /** What changed ("Spin drills added: 4 × 1 min at 100–110 rpm", "6 × 15 s at 200 % → 6 × 30 s
   *  at 125 %", "Warm-up: ERG ramp 45 → 65 %"); empty when it plays as stored. */
  notes: string[];
}
/** Pass the planned session or library workout it comes from (kind and seed of the indoor
 *  form); a plain workout (editor, generator) needs neither. */
export const indoorPreview = (workout: Workout, sessionId: string | null = null, workoutId: string | null = null) =>
  invoke<IndoorPreview>("workout_indoor_preview", { workout, sessionId, workoutId });
export const generate = (request: GenRequest) => invoke<GenResult>("workout_generate", { request });
/** A replacement for `options[index]`; `n` counts the swaps of that card (1, 2, …). */
export const generateSwap = (request: GenRequest, options: GenCard[], index: number, n: number) =>
  invoke<GenCard>("workout_generate_swap", { request, options, index, n });
