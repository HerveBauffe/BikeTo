// Typed wrappers around the storage commands and the `ride:recorded` event
//. Types mirror velo-core/src/activity.rs and
// src-tauri/src/{storage,recorder}.rs (serde camelCase) by hand: keep them in sync.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { tzOffsetMin, type RideAnalysis } from "./analytics";
import type { ChartSegment } from "./ride";
import type { TaskView } from "./wear";

export type ActivitySource = "app" | "fitImport" | "garmin";
/** `cycling` = road (D-38); the four cycling sports are one family for analytics and plans. */
export type Sport =
  | "indoorCycling" | "cycling" | "gravelCycling" | "mountainBiking"
  | "running" | "walking" | "swimming" | "strength" | "other";

/** velo_core::activity::Activity. Times in ms since the Unix epoch. */
export interface Activity {
  id: string;
  updatedAt: number;
  deleted: boolean;
  startTime: number;
  name: string;
  source: ActivitySource;
  sport: Sport;
  workoutName: string | null;
  /** Elapsed wall time, pauses included (s). */
  durationS: number;
  /** Time spent riding (s). */
  movingS: number;
  distanceM: number | null;
  avgPowerW: number | null;
  maxPowerW: number | null;
  npW: number | null;
  if: number | null;
  tss: number | null;
  avgCadenceRpm: number | null;
  maxCadenceRpm: number | null;
  avgHrBpm: number | null;
  maxHrBpm: number | null;
  kj: number;
  plannedTss: number | null;
  ftpW: number | null;
  /** 1–10 (D-23). */
  rpe: number | null;
  notes: string | null;
  bikeId: string | null;
  /** Per-ride analysis (D-33); missing/null on old records until the backfill runs. */
  analysis?: RideAnalysis | null;
  /** Library workout ridden (D-35); missing on older records. */
  workoutId?: string | null;
  /** Planned session ridden (D-35); missing on older records. */
  sessionId?: string | null;
  /** Garmin Connect activity id (D-42): pulled from Garmin, or matched to the watch recording; missing when none. */
  garminId?: number | null;
  /** A ride without a strap: whether its watch recording gave the heart rate (absent: not asked yet). */
  watchHr?: boolean | null;
}

/** `ride:recorded` payload, and the result of `recovery_save`. */
export interface Recorded {
  activity: Activity | null;
  /** Why nothing was saved (too short, or an error). */
  note: string | null;
  /** Maintenance tasks of the ride's bike that became due/overdue with this ride (D-38). */
  alerts: TaskView[];
}

/** An unfinished ride left in the journal (crash recovery). */
export interface PendingRide {
  rideId: string;
  startTimeMs: number;
  name: string;
  workoutName: string | null;
  ftpW: number;
  plannedTss: number | null;
  /** Elapsed wall time when last journaled (s). */
  durationS: number;
  /** Seconds of riding journaled. */
  movingS: number;
  /** "Continue ride" is possible (journal has resume data and the workout was not at its end). */
  canContinue: boolean;
  /** Workout position at the last journal flush (s); null for journals without resume data. */
  elapsedS: number | null;
}

export const list = () => invoke<Activity[]>("activity_list");
export const get = (id: string) => invoke<Activity>("activity_get", { id });
export const setRpe = (id: string, rpe: number | null) => invoke<Activity>("activity_set_rpe", { id, rpe });
export const remove = (id: string) => invoke<null>("activity_delete", { id });
/** Set (or clear) the bike of rides; non-cycling ids are skipped. Resolves to the number changed. */
export const activitySetBike = (ids: string[], bikeId: string | null) => invoke<number>("activity_set_bike", { ids, bikeId });
/** Change the ride type of cycling rides (cycling family only). Resolves to the number changed. */
export const activitySetSport = (ids: string[], sport: Sport) => invoke<number>("activity_set_sport", { ids, sport });
export const fitPath = (id: string) => invoke<string>("activity_fit_path", { id });
/** Opens a save dialog (Android: the system file picker). Resolves to the location, or null when cancelled. */
export const exportFit = (id: string) => invoke<string | null>("activity_export_fit", { id });

export const pendingRides = () => invoke<PendingRide[]>("recovery_list");
export const recoverRide = (rideId: string) => invoke<Recorded>("recovery_save", { rideId });
export const discardRide = (rideId: string) => invoke<null>("recovery_discard", { rideId });

export const onRecorded = (f: (r: Recorded) => void): Promise<UnlistenFn> =>
  listen<Recorded>("ride:recorded", (e) => f(e.payload));

// ---------------------------------------------------------------------------
// The planned workout lined up with a ride (D-55)

export type AlignMethod = "stepIndex" | "laps" | "offset";
export type Verdict = "hit" | "under" | "over";

export interface StepFit {
  /** Index into `ActivityWorkout.segments`. */
  segment: number;
  /** Sample ranges ridden for this step, end exclusive; empty = not ridden. */
  pieces: [number, number][];
  targetStartW: number | null;
  targetEndW: number | null;
  plannedS: number;
  actualS: number;
  avgW: number | null;
  verdict: Verdict | null;
}

export interface WorkoutFit {
  method: AlignMethod;
  steps: StepFit[];
}

export interface ActivityWorkout {
  sessionId: string;
  title: string;
  plannedTss: number;
  plannedDurationS: number;
  segments: ChartSegment[];
  fit: WorkoutFit;
}

/** The session the ride stands for (paired as the Calendar pairs them: never one that refused
 *  it), and its workout lined up with the ride (null when there is none to compare). */
export interface PlannedFit {
  sessionId: string | null;
  workout: ActivityWorkout | null;
}

export const workoutFit = (id: string) => invoke<PlannedFit>("activity_workout", { id, tzOffsetMin: tzOffsetMin() });
