// Typed wrappers around the workout library commands.
// Types mirror src-tauri/src/library.rs (camelCase) and velo-core/src/workout.rs
// (`Workout` is snake_case, as serde writes it) by hand: keep them in sync.
import { invoke } from "@tauri-apps/api/core";
import type { ChartSegment, Cue, RideInfo } from "./ride";

export type Category =
  | "recovery" | "endurance" | "tempo" | "sweetSpot" | "threshold" | "vo2max" | "anaerobic" | "mixed" | "ftpTest";
export type WorkoutSource = "builtIn" | "imported" | "created" | "generated";

// ---- velo_core::workout (snake_case) ----

export type RampRole = "ramp" | "warmup" | "cooldown";
export interface WorkoutCue { offset_s: number; message: string }

/** velo_core::workout::Block (`kind` flattened into a `type` tag). Powers are fractions of FTP. */
export type Block = (
  | { type: "steady"; duration_s: number; power: number; cadence?: number }
  | { type: "ramp"; role?: RampRole; duration_s: number; power_start: number; power_end: number; cadence?: number }
  | {
      type: "intervals"; repeat: number; on_duration_s: number; off_duration_s: number;
      on_power: number; off_power: number; on_cadence?: number; off_cadence?: number;
    }
  | { type: "free_ride"; duration_s: number; cadence?: number }
  | { type: "max_effort"; duration_s: number; cadence?: number }
) & { cues?: WorkoutCue[] };

export interface Workout {
  name: string;
  author: string;
  description: string;
  sport: "bike" | "run";
  tags: string[];
  blocks: Block[];
}

// ---- library records and DTOs (camelCase) ----

/** The `workout` record (D-09). Times in ms since the Unix epoch. */
export interface StoredWorkout {
  id: string;
  updatedAt: number;
  deleted: boolean;
  createdAt: number;
  source: WorkoutSource;
  favorite: boolean;
  /** null = derived from the workout. */
  categoryOverride: Category | null;
  /** Start time of the latest saved ride of this workout. */
  lastRiddenAt: number | null;
  workout: Workout;
}

/** What `workout_list` returns per workout (no blocks). */
export interface WorkoutSummary {
  id: string;
  name: string;
  description: string;
  author: string;
  tags: string[];
  /** Effective category (override, else derived). */
  category: Category;
  categoryAuto: boolean;
  favorite: boolean;
  source: WorkoutSource;
  createdAt: number;
  updatedAt: number;
  lastRiddenAt: number | null;
  durationS: number;
  /** Estimated TSS. */
  tss: number;
  /** Estimated intensity factor. */
  if: number;
  /** Seconds in chart zones Z1..Z6 (chart.ts `ZONES`). */
  zoneS: number[];
  /** Seconds without a target (free ride). */
  freeS: number;
  segments: ChartSegment[];
  /** One line for the main set (D-49): "4 × 8 min @ 105 %", "60 min @ 65 %", "Ramp test". */
  mainSet: string;
  /** The main set's target power, fractions of FTP ([start, end]); null without one. */
  mainSetPower: [number, number] | null;
}

export interface WorkoutDetail {
  record: StoredWorkout;
  summary: WorkoutSummary;
  /** Text cues at absolute workout times. */
  cues: Cue[];
}

/** `workout_save` input: no `id` = create. `categoryOverride` replaces the stored one; `favorite` absent = kept. */
export interface WorkoutDraft {
  id?: string | null;
  workout: Workout;
  categoryOverride?: Category | null;
  favorite?: boolean;
  /** New records only: "created" (default) or "generated". */
  source?: WorkoutSource;
}

export interface ImportFile { fileName: string; xml: string }
export interface ImportResult {
  imported: WorkoutSummary[];
  skipped: { fileName: string; reason: string }[];
}

export const list = () => invoke<WorkoutSummary[]>("workout_list");
export const get = (id: string) => invoke<WorkoutDetail>("workout_get", { id });
export const save = (draft: WorkoutDraft) => invoke<WorkoutDetail>("workout_save", { draft });
export const remove = (id: string) => invoke<null>("workout_delete", { id });
/** Tombstone several workouts in one transaction; resolves to how many were deleted. */
export const removeMany = (ids: string[]) => invoke<number>("workout_delete_many", { ids });
export const duplicate = (id: string) => invoke<WorkoutDetail>("workout_duplicate", { id });
export const setFavorite = (id: string, favorite: boolean) =>
  invoke<WorkoutSummary>("workout_set_favorite", { id, favorite });
export const importZwo = (files: ImportFile[]) => invoke<ImportResult>("workout_import_zwo", { files });
/** Opens a save dialog (Android: the system file picker). Resolves to the location, or null when cancelled. */
export const exportZwo = (id: string) => invoke<string | null>("workout_export_zwo", { id });
/** Load a library workout as the current ride, in its indoor form (D-46). */
export const rideLoad = (id: string) => invoke<RideInfo>("ride_load_workout", { id });
