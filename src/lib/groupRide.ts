import type { GroupFeel } from "./plan";

/** Intensity factor of each feel; mirrors `GROUP_IF` in velo-core. */
const GROUP_IF: Record<GroupFeel, number> = { easy: 0.6, steady: 0.7, hard: 0.8 };

export const GROUP_FEELS: { value: GroupFeel; label: string }[] = [
  { value: "easy", label: "Easy" },
  { value: "steady", label: "Steady" },
  { value: "hard", label: "Hard" },
];

export const feelLabel = (f: GroupFeel) => GROUP_FEELS.find((x) => x.value === f)!.label;

/** Estimated TSS of a group ride (display only; the plan holds the real value):
 *  min / 60 × IF² × 100, rounded to 1 decimal like the Rust side. */
export function groupEstimate(durationMin: number, feel: GroupFeel): number {
  const f = GROUP_IF[feel];
  return Math.round((durationMin / 60) * f * f * 100 * 10) / 10;
}
