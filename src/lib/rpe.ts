// RPE (rating of perceived exertion, 1–10, D-23): labels and stepping (pure, tested).

export const RPE_MIN = 1;
export const RPE_MAX = 10;
export const RPE_VALUES = Array.from({ length: RPE_MAX - RPE_MIN + 1 }, (_, i) => RPE_MIN + i);

/** Short label: 1–2 very easy, 3–4 easy, 5–6 moderate, 7–8 hard, 9–10 max effort. */
export function rpeLabel(rpe: number | null | undefined): string {
  if (rpe == null || !Number.isFinite(rpe) || rpe < RPE_MIN || rpe > RPE_MAX) return "Not rated";
  if (rpe <= 2) return "Very easy";
  if (rpe <= 4) return "Easy";
  if (rpe <= 6) return "Moderate";
  if (rpe <= 8) return "Hard";
  return "Max effort";
}

/** One-line hint for each band. */
export function rpeHint(rpe: number | null | undefined): string {
  switch (rpeLabel(rpe)) {
    case "Very easy": return "Could go all day";
    case "Easy": return "Comfortable, easy breathing";
    case "Moderate": return "Talking in short sentences";
    case "Hard": return "A few words at a time";
    case "Max effort": return "Nothing left";
    default: return "How hard did it feel?";
  }
}
