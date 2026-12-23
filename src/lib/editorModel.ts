// Workout editor logic (pure, tested): block list operations, block defaults and labels,
// number stepping and parsing, drag-and-drop target, dirty check, debounce.
import type { Block, Workout } from "./library";

export type BlockType = Block["type"];

export const BLOCK_TYPES: { type: BlockType; label: string }[] = [
  { type: "steady", label: "Steady" },
  { type: "ramp", label: "Ramp" },
  { type: "intervals", label: "Intervals" },
  { type: "free_ride", label: "Free ride" },
  { type: "max_effort", label: "Max effort" },
];

export const blockTypeLabel = (t: BlockType) => BLOCK_TYPES.find((x) => x.type === t)?.label ?? t;

/** A new block of a type, with sensible values. */
export function newBlock(type: BlockType): Block {
  switch (type) {
    case "steady": return { type, duration_s: 300, power: 0.65 };
    case "ramp": return { type, role: "ramp", duration_s: 600, power_start: 0.5, power_end: 0.75 };
    case "intervals":
      return { type, repeat: 5, on_duration_s: 60, off_duration_s: 60, on_power: 1.1, off_power: 0.55 };
    case "free_ride": return { type, duration_s: 600 };
    case "max_effort": return { type, duration_s: 20 };
  }
}

/** Total seconds of one block. */
export function blockDuration(b: Block): number {
  return b.type === "intervals" ? b.repeat * (b.on_duration_s + b.off_duration_s) : b.duration_s;
}

const ROLE_NAMES = { ramp: "Ramp", warmup: "Warm-up", cooldown: "Cool-down" } as const;

/** A block on one line: "Intervals, 4 times" and "98 %, 55 %"; "Warm-up" and "45 to 72 %". */
export function blockSummary(b: Block): { name: string; power: string } {
  switch (b.type) {
    case "steady": return { name: "Steady", power: `${pct(b.power)} %` };
    case "ramp": return { name: ROLE_NAMES[b.role ?? "ramp"], power: `${pct(b.power_start)} to ${pct(b.power_end)} %` };
    case "intervals":
      return { name: `Intervals, ${b.repeat} time${b.repeat === 1 ? "" : "s"}`, power: `${pct(b.on_power)} %, ${pct(b.off_power)} %` };
    default: return { name: blockTypeLabel(b.type), power: "" };
  }
}

export const emptyWorkout = (): Workout => ({ name: "", author: "", description: "", sport: "bike", tags: [], blocks: [] });

// ---- list operations (return new arrays) ----

export function moveItem<T>(list: T[], from: number, to: number): T[] {
  if (from < 0 || from >= list.length) return list;
  const t = Math.max(0, Math.min(list.length - 1, to));
  if (t === from) return list;
  const out = [...list];
  const [x] = out.splice(from, 1);
  out.splice(t, 0, x);
  return out;
}

export function removeAt<T>(list: T[], i: number): T[] {
  return i < 0 || i >= list.length ? list : [...list.slice(0, i), ...list.slice(i + 1)];
}

export function insertAt<T>(list: T[], i: number, x: T): T[] {
  const at = Math.max(0, Math.min(list.length, i));
  return [...list.slice(0, at), x, ...list.slice(at)];
}

/** A row in the block editor: a stable key for the keyed `#each` and the block. */
export interface Row { key: number; block: Block }

let nextKey = 1;
export const toRows = (blocks: Block[]): Row[] => blocks.map((block) => ({ key: nextKey++, block }));
export const newRow = (block: Block): Row => ({ key: nextKey++, block });

/** Copy of row `i` (deep, cues included) inserted right after it. */
export function duplicateRow(rows: Row[], i: number): Row[] {
  if (i < 0 || i >= rows.length) return rows;
  return insertAt(rows, i + 1, newRow(plainCopy(rows[i].block)));
}

/** Deep copy through JSON (works on Svelte state proxies too). */
function plainCopy<T>(x: T): T {
  return JSON.parse(JSON.stringify(x)) as T;
}

/** Index a dragged row lands at, from the pointer's y and the rows' [top, bottom] (in list
 *  order, the dragged one included): the number of other rows whose middle is above y. */
export function dropIndex(y: number, rects: { top: number; bottom: number }[], from: number): number {
  let n = 0;
  rects.forEach((r, i) => {
    if (i !== from && y > (r.top + r.bottom) / 2) n++;
  });
  return n;
}

// ---- numbers ----

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Duration step for −/+: finer for short blocks. */
export function durationStep(s: number, dir: 1 | -1): number {
  const base = dir > 0 ? s : s - 1;
  return base < 60 ? 5 : base < 300 ? 15 : base < 1200 ? 30 : 60;
}

/** Next duration on the step grid (snaps to it first), within [min, 24 h]. */
export function stepDuration(s: number, dir: 1 | -1, min = 1): number {
  const st = durationStep(s, dir);
  const next = dir > 0 ? Math.floor(s / st) * st + st : Math.ceil(s / st) * st - st;
  return clamp(next, min, 86400);
}

/** Next value on a grid of `step` (snaps first), within [lo, hi]. */
export function stepGrid(v: number, dir: 1 | -1, step: number, lo: number, hi: number): number {
  const next = dir > 0 ? Math.floor(v / step + 1e-9) * step + step : Math.ceil(v / step - 1e-9) * step - step;
  return clamp(next, lo, hi);
}

/** "m:ss" or "h:mm:ss". */
export function formatDuration(s: number): string {
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** Parse a typed duration: "90" (seconds), "1:30", "1:02:00", "5m", "1m30s", "1h5m", "45s". */
export function parseDuration(text: string): number | null {
  const t = text.trim().toLowerCase().replace(/\s+/g, "");
  if (!t) return null;
  if (/^\d+$/.test(t)) return Number(t);
  if (/^\d+(:\d{1,2}){1,2}$/.test(t)) {
    const parts = t.split(":").map(Number);
    if (parts.slice(1).some((p) => p >= 60)) return null;
    return parts.reduce((acc, p) => acc * 60 + p, 0);
  }
  const m = /^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$/.exec(t);
  if (!m || (!m[1] && !m[2] && !m[3])) return null;
  return Number(m[1] ?? 0) * 3600 + Number(m[2] ?? 0) * 60 + Number(m[3] ?? 0);
}

/** Fraction of FTP → whole percent. */
export const pct = (f: number) => Math.round(f * 100);
/** Fraction of FTP → watts at `ftpW`. */
export const watts = (f: number, ftpW: number) => Math.round(f * ftpW);

// ---- dirty and timing ----

/** Comparable form of what the editor saves. */
export const snapshot = (w: Workout) => JSON.stringify(w);

/** Unsaved changes: the workout differs from the loaded one. */
export const isDirty = (initial: string, w: Workout) => snapshot(w) !== initial;

export interface Debounced<A extends unknown[]> {
  (...args: A): void;
  /** Run a pending call now. */
  flush(): void;
  cancel(): void;
  pending(): boolean;
}

export function debounce<A extends unknown[]>(fn: (...args: A) => void, ms: number): Debounced<A> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last: A | null = null;
  const run = () => {
    timer = undefined;
    const a = last;
    last = null;
    if (a) fn(...a);
  };
  const d = ((...args: A) => {
    last = args;
    clearTimeout(timer);
    timer = setTimeout(run, ms);
  }) as Debounced<A>;
  d.flush = () => {
    clearTimeout(timer);
    run();
  };
  d.cancel = () => {
    clearTimeout(timer);
    timer = undefined;
    last = null;
  };
  d.pending = () => last !== null;
  return d;
}

/** Keeps only the latest of overlapping async calls: `wrap(p)` resolves to `{ value }`, or
 *  to `null` when a newer call started in the meantime. */
export function latestOnly() {
  let seq = 0;
  return async <T>(p: Promise<T>): Promise<{ value: T } | null> => {
    const n = ++seq;
    const value = await p;
    return n === seq ? { value } : null;
  };
}
