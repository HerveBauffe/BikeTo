// What the rider can train with (D-63): `velo_core::strength::Equipment`, and the choices offered.
export interface Equipment {
  pullUpBar: boolean;
  /** A bench, a stable chair or a step. */
  bench: boolean;
  band: boolean;
  /** Weights in kg, each that of one. */
  dumbbells: number[];
  kettlebells: number[];
  /** The loads the barbell can take, the bar included (kg). */
  barbell: { from: number; to: number } | null;
  /** To squat under the barbell. */
  rack: boolean;
}

/** Same as `Equipment::default()` in Rust: what the plan uses until the rider says. */
export const DEFAULT_EQUIPMENT: Equipment = { pullUpBar: true, bench: true, band: false, dumbbells: [], kettlebells: [], barbell: null, rack: false };

export type WeightKind = "dumbbells" | "kettlebells";
/** The usual weights (kg); others can be typed. */
export const WEIGHTS: Record<WeightKind, number[]> = {
  dumbbells: [2, 4, 5, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30],
  kettlebells: [4, 6, 8, 10, 12, 16, 20, 24, 28, 32],
};
export const WEIGHT_MIN = 1, WEIGHT_MAX = 100, BAR_MIN = 5, BAR_MAX = 300;

/** The usual weights and the rider's own, sorted. */
export const weightChoices = (kind: WeightKind, own: number[]): number[] =>
  [...new Set([...WEIGHTS[kind], ...own])].sort((a, b) => a - b);

export const toggleWeight = (list: number[], kg: number): number[] =>
  (list.includes(kg) ? list.filter((x) => x !== kg) : [...list, kg]).sort((a, b) => a - b);

/** A typed weight on the half kilo, or null. */
export function parseWeight(text: string): number | null {
  const v = Math.round(Number(text.trim().replace(",", ".")) * 2) / 2;
  return text.trim() && Number.isFinite(v) && v >= WEIGHT_MIN && v <= WEIGHT_MAX ? v : null;
}

/** "Pull-up bar, chair, dumbbells 8 to 16 kg". */
export function equipmentText(e: Equipment | null): string {
  if (!e) return "Not set: a pull-up bar and a chair";
  const span = (name: string, l: number[]) => l.length ? `${name} ${l[0]}${l.length > 1 ? ` to ${l[l.length - 1]}` : ""} kg` : "";
  const text = [
    e.pullUpBar && "pull-up bar", e.bench && "bench or chair", e.band && "elastic bands",
    span("dumbbells", e.dumbbells), span("kettlebells", e.kettlebells), e.barbell && "barbell", e.rack && "rack",
  ].filter(Boolean).join(", ");
  return text ? text[0].toUpperCase() + text.slice(1) : "Nothing: your own weight";
}
