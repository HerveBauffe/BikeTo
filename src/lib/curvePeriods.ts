// The periods the power curve can compare: which there are, and their dates.
import { invoke } from "@tauri-apps/api/core";
import { shiftDay, tzOffsetMin, type CurvePoint, type Day } from "./analytics";
import { blockSpan, blockTitle, type BlockReview } from "./blocks";

export interface Period { key: string; label: string; from: Day | null; to: Day | null }

/** `years` newest first; `blocks` oldest first. */
export function periods(today: Day, years: number[], blocks: BlockReview[]): Period[] {
  return [
    { key: "all", label: "All time", from: null, to: null },
    { key: "90", label: "Last 90 days", from: shiftDay(today, -89), to: null },
    { key: "90-before", label: "90 days, a year ago", from: shiftDay(today, -89 - 364), to: shiftDay(today, -364) },
    { key: "365", label: "Last 12 months", from: shiftDay(today, -364), to: null },
    ...years.map((y) => ({ key: String(y), label: String(y), from: `${y}-01-01`, to: `${y}-12-31` })),
    ...[...blocks].reverse().map((b) => ({ key: b.start, label: `${blockTitle(b)}, ${blockSpan(b)}`, from: b.start, to: b.end })),
  ];
}

export const powerCurvePeriod = (p: Pick<Period, "from" | "to">) => invoke<CurvePoint[]>("power_curve_period", { from: p.from, to: p.to, tzOffsetMin: tzOffsetMin() });
