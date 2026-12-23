// Display helpers (pure, tested).

/** Seconds → "m:ss" or "h:mm:ss". Negative values are clamped to 0. */
export function clock(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds)) return "—";
  const s = Math.max(0, Math.round(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** Whole number or a dash. */
export const num = (v: number | null | undefined, digits = 0): string =>
  v == null || !Number.isFinite(v) ? "—" : v.toFixed(digits);

/** Duration in minutes, for workout cards: "45 min", "1 h 05". */
export function minutes(seconds: number): string {
  const m = Math.round(seconds / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}`;
}

/** Duration for library cards: "55 min", "1 h", "1 h 4 min" (rounded to the minute). */
export function hoursMin(seconds: number): string {
  const m = Math.max(0, Math.round(seconds / 60));
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
}

/** How far the actual value is from the target: "ok" within ±tol, else "low"/"high". */
export function vsTarget(actual: number | null, target: number | null, tol: number): "ok" | "low" | "high" | null {
  if (actual == null || target == null) return null;
  if (actual < target - tol) return "low";
  if (actual > target + tol) return "high";
  return "ok";
}

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** Local date for lists: "Today 18:05", "Yesterday 07:30", "Sat 14 Nov 18:05", "Sat 14 Nov 2025 18:05" (other year). */
export function dateTime(ms: number | null | undefined, now: number = Date.now()): string {
  if (ms == null || !Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  const n = new Date(now);
  const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  const days = Math.round((startOfDay(n) - startOfDay(d)) / 86_400_000);
  if (days === 0) return `Today ${hm}`;
  if (days === 1) return `Yesterday ${hm}`;
  const year = d.getFullYear() === n.getFullYear() ? "" : ` ${d.getFullYear()}`;
  return `${DAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}${year} ${hm}`;
}

/** Distance in km with one decimal, or a dash. */
export const km = (m: number | null | undefined): string => (m == null || !Number.isFinite(m) ? "—" : (m / 1000).toFixed(1));

/** "just now", "12 min ago", "3 h ago", then the date ("Yesterday 07:30", "Sat 14 Nov 18:05"). */
export function ago(ms: number | null | undefined, now: number = Date.now()): string {
  if (ms == null || !Number.isFinite(ms)) return "—";
  const min = Math.floor((now - ms) / 60_000);
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  if (min < 24 * 60) return `${Math.floor(min / 60)} h ago`;
  return dateTime(ms, now);
}

/** Local date with the year: "25 Aug 2026". */
export function dayMonthYear(ms: number): string {
  const d = new Date(ms);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}
