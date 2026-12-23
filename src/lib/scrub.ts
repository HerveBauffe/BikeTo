// Scrubbable charts: a focused chart takes the left/right arrow keys to move its cursor.
// Pointer users hover or drag.

/** Cursor index moved by `dir`, clamped to [0, n − 1]. */
export function stepIndex(i: number, dir: number, n: number): number {
  if (n <= 0) return 0;
  return Math.min(n - 1, Math.max(0, i + dir));
}

/**
 * A `keydown` handler for a focused chart: left/right call `step(±1)`, which returns false when
 * the cursor is already at that end (the key then keeps its default behaviour).
 */
export function scrubKey(step: (dir: 1 | -1) => boolean): (e: KeyboardEvent) => void {
  return (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    if (step(e.key === "ArrowLeft" ? -1 : 1)) e.preventDefault();
  };
}
