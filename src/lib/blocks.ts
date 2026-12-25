// The review of a training block (velo-core/src/analytics/block.rs), its period and what follows.
import { invoke } from "@tauri-apps/api/core";
import { shiftDay, tzOffsetMin, type Day } from "./analytics";
import { shortDate } from "./dashboardView";
import { PHASE_LABELS, type Phase } from "./plan";

export interface BlockWeek { start: Day; phase: Phase; tss: number; plannedTss: number }
export interface Change { before: number; after: number }
export interface BlockReview {
  start: Day;
  /** Its last day, a Sunday. */
  end: Day;
  phase: Phase;
  headline: string;
  weeks: BlockWeek[];
  /** CTL. */
  fitness: Change;
  aerobic: (Change & { bpm: number; indoors: boolean }) | null;
  /** The best of the 90 days before, and of the block. */
  bests: (Change & { durationS: number })[];
  /** The next two phases of the plan. */
  next: { phase: Phase; start: Day; weeks: number }[];
}

/** The finished blocks of the active plan, oldest first. */
export const blockReviews = () => invoke<BlockReview[]>("block_reviews", { tzOffsetMin: tzOffsetMin() });

export const blockSpan = (b: Pick<BlockReview, "start" | "end">) => `${shortDate(b.start)} to ${shortDate(b.end)}`;
export const blockTitle = (b: Pick<BlockReview, "phase">) => `${PHASE_LABELS[b.phase]} block`;

/** The block that ended in the last seven days: Today points to its review. */
export const justEnded = (all: BlockReview[], today: Day): BlockReview | null => {
  const b = all[all.length - 1];
  return b && today > b.end && today <= shiftDay(b.end, 7) ? b : null;
};

/** "Base for 2 weeks, then Build from 4 Jan." Null at the end of the plan. */
export function nextText(next: BlockReview["next"]): string | null {
  const [a, b] = next;
  if (!a) return null;
  return `${PHASE_LABELS[a.phase]} for ${a.weeks} week${a.weeks > 1 ? "s" : ""}${b ? `, then ${PHASE_LABELS[b.phase]} from ${shortDate(b.start)}` : ""}.`;
}
