// Typed wrappers around the ride commands and events.
// Types mirror velo-core/src/ride.rs (serde camelCase) by hand: keep them in sync.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { TracePoint } from "./chart";

/** velo_core::ride::Command (unit variants are strings, data variants single-key objects). */
export type Command =
  | "start" | "pause" | "resume" | "togglePause" | "stop"
  | "skipForward" | "skipBack"
  | "intensityUp" | "intensityDown"
  | "shiftUp" | "shiftDown"
  | { seekBy: number }
  | { seekTo: number }
  | { adjustIntensity: number }
  | { setVirtualShifting: boolean };

export type Status = "ready" | "running" | "paused" | "autoPaused" | "finished";
export type Mode = "erg" | "freeRide" | "virtualGears";
export type GuardState = "normal" | "softStart" | "stall" | "ramp";

/** velo_core::ride::RideState, the `ride:state` / `ride:finished` payload. */
export interface RideState {
  status: Status;
  mode: Mode;
  /** Position in the workout (s). */
  elapsedS: number;
  durationS: number;
  workoutRemainingS: number;
  /** Time spent riding, unaffected by skips (s). */
  movingS: number;
  /** Wall time since the start, pauses included (s). */
  totalS: number;
  segmentIndex: number | null;
  segmentCount: number;
  segmentElapsedS: number;
  segmentRemainingS: number;
  /** Target sent to the trainer (after soft start / anti-stall, or the virtual-gear target). */
  targetPowerW: number | null;
  /** Program power × intensity × FTP, before the guard. */
  baseTargetPowerW: number | null;
  targetCadenceRpm: number | null;
  intensityPct: number;
  guard: GuardState;
  /** Virtual gear, 1-based. */
  gear: number;
  gearCount: number;
  gearRatio: number;
  virtualSpeedKmh: number | null;
  virtualShifting: boolean;
}

export type SegmentKind =
  | "steady" | "warmup" | "cooldown" | "ramp"
  | "intervalOn" | "intervalOff" | "freeRide" | "maxEffort";

export interface ChartSegment {
  startS: number;
  durationS: number;
  kind: SegmentKind;
  /** Fraction of FTP; null = no ERG target (free ride). */
  powerStart: number | null;
  powerEnd: number | null;
  cadence: number | null;
  rep: { index: number; count: number } | null;
}

/** velo_core::workout::StepTarget: what a step asks for (powers are fractions of FTP). */
export type StepTarget =
  | { kind: "steady"; power: number }
  | { kind: "ramp"; from: number; to: number }
  | { kind: "freeRide" }
  | { kind: "maxEffort" };

/** velo_core::workout::Step: one per segment, same index (so `segmentIndex` is the current step). */
export interface Step {
  startS: number;
  durationS: number;
  target: StepTarget;
  cadence: number | null;
  /** Repeat counter, only on the "on" part of an interval block. */
  rep: { index: number; count: number } | null;
}

export interface Cue { timeS: number; message: string }

export interface RideInfo {
  name: string;
  description: string;
  durationS: number;
  ftpW: number;
  segments: ChartSegment[];
  steps: Step[];
  cues: Cue[];
  estimatedTss: number;
}

/** `recovery_continue` result: the continued ride and the power trace recorded before the crash. */
export interface ContinuedRide {
  info: RideInfo;
  trace: TracePoint[];
}

/** `ride_current` result: the loaded ride, for a page that was hidden or reloaded while it went on. */
export interface CurrentRide {
  info: RideInfo;
  state: RideState | null;
  trace: TracePoint[];
}

export const current = () => invoke<CurrentRide | null>("ride_current");
export const loadFreeRide = () => invoke<RideInfo>("ride_load_free_ride");
/** Continue an unfinished ride from the journal (paused at its last position). */
export const continueRide = (rideId: string) => invoke<ContinuedRide>("recovery_continue", { rideId });
export const command = (command: Command) => invoke<RideState>("ride_command", { command });
export const unload = () => invoke<null>("ride_unload");
export const setSettings = (ftpW: number, weightKg: number) =>
  invoke<null>("ride_settings_set", { ftpW, weightKg });

export const onState = (f: (s: RideState) => void): Promise<UnlistenFn> =>
  listen<RideState>("ride:state", (e) => f(e.payload));
export const onCue = (f: (c: Cue) => void): Promise<UnlistenFn> =>
  listen<Cue>("ride:cue", (e) => f(e.payload));
export const onFinished = (f: (s: RideState) => void): Promise<UnlistenFn> =>
  listen<RideState>("ride:finished", (e) => f(e.payload));
