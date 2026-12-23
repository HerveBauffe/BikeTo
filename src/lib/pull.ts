// Pulling a bottom sheet down by its handle.

/** Let go after `dy` px down in `ms`: far enough, or a quick flick, closes the sheet. */
export const pullCloses = (dy: number, ms: number): boolean => dy > 96 || (dy > 24 && dy / Math.max(1, ms) > 0.5);
