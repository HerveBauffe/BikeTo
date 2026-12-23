/** SVG path of a wavy arc: `waves` crests (over the full circle) of amplitude `amp` around radius
 *  `r`, clockwise between two fractions of a turn from the top. */
export function wavyArc(cx: number, cy: number, r: number, amp: number, waves: number, from: number, to: number): string {
  const n = Math.max(2, Math.ceil(200 * (to - from)));
  const pts = Array.from({ length: n + 1 }, (_, i) => {
    const t = 2 * Math.PI * (from + ((to - from) * i) / n);
    const d = r + amp * Math.cos(waves * t);
    return `${(cx + d * Math.sin(t)).toFixed(1)} ${(cy - d * Math.cos(t)).toFixed(1)}`;
  });
  return `M${pts.join("L")}`;
}

/** SVG path of a scalloped circle. */
export const cogPath = (cx: number, cy: number, r: number, amp: number, teeth = 10): string => `${wavyArc(cx, cy, r, amp, teeth, 0, 1)}Z`;
