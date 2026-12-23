// The current ride session: engine info and state, the 1 s trace, cue toasts and the summary.
// The ride is recorded and saved by Rust (recorder.rs); `ride:recorded` brings the saved activity.
// Listeners are installed once by App (`startRideListeners`).
import * as ride from "../ride";
import type { Command, Cue, RideInfo, RideState } from "../ride";
import type { TracePoint } from "../chart";
import * as activities from "../activities";
import * as library from "../library";
import { rideLoadSession } from "../plan";
import type { Recorded } from "../activities";
import { devices } from "./devices.svelte";
import { go, reset } from "./router.svelte";
import { pushRideSettings } from "./settings.svelte";

/** What the summary screen knows before (and besides) the saved activity. */
export interface Summary {
  name: string;
  totalS: number;
  plannedTss: number;
  completed: boolean;
}

export const session = $state({
  info: null as RideInfo | null,
  state: null as RideState | null,
  /** Actual power by workout time, one point per second, for the chart. */
  trace: [] as TracePoint[],
  toasts: [] as (Cue & { id: number })[],
  summary: null as Summary | null,
  /** The saved activity (or why nothing was saved); null until `ride:recorded` arrives. */
  recorded: null as Recorded | null,
  /** A ride continued after a crash that has not resumed yet (status text hint). */
  continued: false,
  error: null as string | null,
});

// Plain (non-reactive) bookkeeping.
let lastTraceS = -1;
let finished = false;
let toastId = 0;

async function load(f: () => Promise<RideInfo | ride.ContinuedRide>) {
  session.error = null;
  try {
    await pushRideSettings();
    const r = await f();
    const continued = "trace" in r;
    session.info = continued ? r.info : r;
    session.state = null;
    session.trace = continued ? r.trace : [];
    session.continued = continued;
    session.toasts = [];
    session.summary = null;
    session.recorded = null;
    lastTraceS = -1;
    finished = false;
    go("ride");
  } catch (e) {
    session.error = String(e);
  }
}

/** Ride a library workout (`ride_load_workout`; a saved ride sets its lastRiddenAt). */
export const startLibraryWorkout = (id: string) => load(() => library.rideLoad(id));
/** Ride a planned session (`ride_load_session`; the saved activity gets `sessionId`). */
export const startPlannedSession = (id: string) => load(() => rideLoadSession(id));
export const startFreeRide = () => load(() => ride.loadFreeRide());
/** Continue an unfinished ride (crash recovery): same ride and journal, paused where it stopped. */
export const continueRide = (rideId: string) => load(() => ride.continueRide(rideId));

export async function send(c: Command) {
  try {
    const s = await ride.command(c);
    onState(s);
    if (s.status === "finished") onFinished(s);
  } catch (e) {
    session.error = String(e);
  }
}

/** End the ride: unload if it never started, else stop (→ summary). */
export async function endRide() {
  if (!session.state || session.state.status === "ready") await leave();
  else await send("stop");
}

/** Release the ride (ERG off) and go home. */
export async function leave() {
  try {
    await ride.unload();
  } catch {
    /* nothing loaded */
  }
  session.info = null;
  session.state = null;
  reset("home");
}

function onState(s: RideState) {
  if (!session.info || finished) return;
  session.state = s;
  if (s.status !== "running") return;
  session.continued = false;
  const t = Math.floor(s.elapsedS);
  if (t !== lastTraceS && devices.data.powerW != null) {
    lastTraceS = t;
    // skips back rewrite the future part of the trace
    session.trace = [...session.trace.filter((p) => p.t < t), { t, w: devices.data.powerW }];
  }
}

function onFinished(s: RideState) {
  if (!session.info || finished) return;
  finished = true;
  session.state = s;
  const info = session.info;
  session.summary = {
    name: info.name || "Ride",
    totalS: s.totalS,
    plannedTss: info.estimatedTss,
    completed: s.workoutRemainingS <= 0.5,
  };
  go("summary", true);
}

/**
 * Bring the ride screen up to date after the page was hidden (it may have missed part of the
 * trace) or reloaded (it lost the ride, which went on in Rust).
 */
async function resync() {
  const r = await ride.current().catch(() => null);
  if (!r) return;
  const lost = !session.info;
  if (lost) {
    finished = false;
    session.info = r.info;
    session.summary = null;
    session.recorded = null;
  } else if (finished) return;
  session.state = r.state;
  session.trace = r.trace;
  lastTraceS = r.trace.at(-1)?.t ?? -1;
  if (lost) go("ride");
}

function onCue(c: Cue) {
  const id = ++toastId;
  session.toasts = [...session.toasts, { ...c, id }].slice(-3);
  setTimeout(() => (session.toasts = session.toasts.filter((t) => t.id !== id)), 7000);
}

export function startRideListeners(): () => void {
  const unlisten = [
    ride.onState(onState),
    ride.onCue(onCue),
    ride.onFinished(onFinished),
    activities.onRecorded((r) => (session.recorded = r)),
  ];
  void resync();
  const onVisible = () => {
    if (document.visibilityState === "visible") void resync();
  };
  document.addEventListener("visibilitychange", onVisible);
  return () => {
    document.removeEventListener("visibilitychange", onVisible);
    unlisten.forEach((p) => p.then((f) => f()).catch(() => {}));
  };
}
