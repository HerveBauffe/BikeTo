import type { WorkoutSummary } from "./library";
import { preview } from "./editor";
import type { PlannedSession } from "./plan";
import type { ChartSegment } from "./ride";

export interface SessionProfile { segments: ChartSegment[]; durationS: number; mainSet: string; mainSetPower: [number, number] | null }

/** The library workout behind a session, if any. */
export const libraryWorkout = (s: Pick<PlannedSession, "kind">, list: WorkoutSummary[]): WorkoutSummary | null => {
  const k = s.kind;
  return k.type === "library" ? list.find((w) => w.id === k.workoutId) ?? null : null;
};

/** A session's chart: its library workout's, else its own workout's (computed by Rust); null without a workout. */
export async function sessionProfile(s: Pick<PlannedSession, "kind" | "workout">, list: WorkoutSummary[]): Promise<SessionProfile | null> {
  const p = libraryWorkout(s, list) ?? (s.workout ? await preview(s.workout) : null);
  return p && { segments: p.segments, durationS: p.durationS, mainSet: p.mainSet, mainSetPower: p.mainSetPower };
}
