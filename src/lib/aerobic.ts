// The words of the endurance card.
import type { Aerobic } from "./analytics";

/** A difference under this is noise. */
const SAME_W = 6;

/** When the bar `back` places before the last one ended: they are three months apart. */
export const barLabel = (back: number) => (back === 0 ? "Now" : back === 4 ? "A year ago" : `${back * 3} months ago`);

/** The last three months against the oldest ones known. */
export function aerobicSays(a: Aerobic): string {
  const last = a.bars.length - 1;
  const i = a.bars.findIndex((b) => b.w != null);
  if (i < 0 || i === last) return "Ride a few more easy, steady hours to see it change.";
  const d = Math.round(a.bars[last].w!) - Math.round(a.bars[i].w!);
  const then = barLabel(last - i).toLowerCase();
  if (Math.abs(d) < SAME_W) return `About the same as ${then}.`;
  return d > 0
    ? `${d} W more than ${then} at the same heart rate: your endurance is better.`
    : `${-d} W less than ${then} at the same heart rate: less endurance, or heat and tiredness.`;
}
