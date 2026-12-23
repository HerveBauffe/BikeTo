// Plan wizard (D-34): pure helpers behind
// src/screens/Plan.svelte (tested in planWizard.test.ts). The plan itself is computed in Rust
// (`plan_preview` / `plan_create`); this only builds the request and lays out what comes back.
import { shiftDay, type Day } from "./analytics";
import { ZONES } from "./chart";
import { daysBetween, weekStartOf, type DaySlot, type EventKind, type GoalFocus, type Phase, type PlanEvent, type PlanLength, type Priority, type PlanRequest, type PlanStyle, type PlanWeek } from "./plan";
import type { Goal } from "./training";

// ---- goal focus ----

/** Bar segments of a goal's intensity focus: the hard riding (Z3–Z6, from `plan_goal_focus`)
 *  normalised to 100 %, in the zone palette; empty shares dropped. */
export function focusSegments(f: Pick<GoalFocus, "hard">): { zone: number; color: string; pct: number; name: string; label: string }[] {
  const sum = f.hard.reduce((a, b) => a + b, 0) || 1;
  return f.hard
    .map((v, i) => {
      const z = ZONES[i + 2];
      const pct = (v / sum) * 100;
      return { zone: i + 2, color: z.color, pct, name: z.label, label: `${z.name} ${z.label} ${Math.round(pct)} %` };
    })
    .filter((s) => s.pct > 0.05);
}

// ---- steps ----

export const PLAN_STEPS = [
  { id: "goal", title: "Goal" },
  { id: "length", title: "Length and races" },
  { id: "week", title: "Your week" },
  { id: "style", title: "Style and check" },
] as const;

export const WEEKS_MIN = 4;
export const WEEKS_MAX = 24;
export const EVENT_WEEKS_MIN = 3;
export const EVENT_WEEKS_MAX = 52;

export const stepWeeks = (n: number, dir: 1 | -1) => Math.min(WEEKS_MAX, Math.max(WEEKS_MIN, Math.round(n) + dir));

/** Plan weeks from `start`'s week to the event's week, inclusive (≤ 0 when the event is before). */
export const eventWeeks = (start: Day, event: Day) => Math.floor(daysBetween(weekStartOf(start), weekStartOf(event)) / 7) + 1;

/** Why the length step can't be left, or null. */
export function lengthProblem(start: Day, today: Day, length: PlanLength): string | null {
  if (daysBetween(today, start) < 0) return "The plan can't start in the past";
  if (length.kind === "weeks") {
    return length.weeks >= WEEKS_MIN && length.weeks <= WEEKS_MAX ? null : `Choose ${WEEKS_MIN}–${WEEKS_MAX} weeks`;
  }
  if (daysBetween(start, length.date) < 0) return "The last race is before the plan starts";
  const w = eventWeeks(start, length.date);
  if (w < EVENT_WEEKS_MIN) return `The last race is too close: a plan needs at least ${EVENT_WEEKS_MIN} weeks`;
  if (w > EVENT_WEEKS_MAX) return `The last race is too far: at most ${EVENT_WEEKS_MAX} weeks (${w} now)`;
  return null;
}

// ---- races (D-61) ----

export const EVENT_KINDS: { value: EventKind; label: string; trains: string }[] = [
  { value: "roadRace", label: "Road race", trains: "Threshold and VO2max" },
  { value: "climb", label: "Climbing", trains: "Sweet spot and threshold" },
  { value: "timeTrial", label: "Time trial", trains: "Endurance and tempo, then threshold" },
  { value: "crit", label: "Criterium", trains: "Short surges" },
  { value: "gravel", label: "Gravel or MTB", trains: "Tempo, then changing pace" },
  { value: "longRide", label: "Long ride", trains: "Tempo and endurance" },
];
export const eventKind = (k: EventKind) => EVENT_KINDS.find((e) => e.value === k) ?? EVENT_KINDS[0];

export const PRIORITIES: { value: Priority; label: string }[] = [
  { value: "a", label: "Main" },
  { value: "b", label: "Important" },
  { value: "c", label: "Minor" },
];

/** A race row to fill in, two weeks after the last one (or `first`). */
export function newRace(races: PlanEvent[], first: Day): PlanEvent {
  const last = races.map((r) => r.date).sort().pop();
  const date = last && last >= first ? shiftDay(last, 14) : first;
  return { date, name: "", kind: "roadRace", priority: races.some((r) => r.priority === "a") ? "b" : "a" };
}

/** Why these races can't be saved, or null. */
export function racesProblem(races: PlanEvent[]): string | null {
  if (!races.length) return "Add at least one race";
  if (new Set(races.map((r) => r.date)).size < races.length) return "Two races are on the same day";
  return null;
}

/** The races as sent: names trimmed, by date. */
export const cleanRaces = (races: PlanEvent[]): PlanEvent[] =>
  races.map((r) => ({ ...r, name: r.name?.trim() || null })).sort((a, b) => (a.date < b.date ? -1 : a.date > b.date ? 1 : 0));

/** The plan runs to its last race. */
export const racesLength = (races: PlanEvent[]): PlanLength => {
  const r = cleanRaces(races).pop();
  return { kind: "event", date: r?.date ?? "", name: r?.name ?? null };
};

/** Ride days with time. */
export const rideDays = (grid: DaySlot[]) => grid.filter((d) => d.ride && d.minutes > 0).length;

export function gridProblem(grid: DaySlot[]): string | null {
  return rideDays(grid) ? null : "Pick at least one ride day";
}

// ---- rest days (D-53) ----

/** Segmented-control keys for the rest-days choice: "auto" or "1".."3". */
export const restKey = (v: number | null | undefined) => (v == null ? "auto" : String(v));
export const restFromKey = (k: string): number | null => (k === "auto" ? null : Number(k));

/** "Auto, 2" (the resolved value when known), "1", "2", "3". */
export function restOptions(autoRest: number | null): { value: string; label: string }[] {
  return [
    { value: "auto", label: autoRest == null ? "Auto" : `Auto, ${autoRest}` },
    { value: "1", label: "1" },
    { value: "2", label: "2" },
    { value: "3", label: "3" },
  ];
}

/** Helper line under the control. */
export const restHelp = (maxStreak: number | null) =>
  `Available days are when you can ride; the plan rests on some of them.${maxStreak == null ? "" : ` At most ${maxStreak} riding days in a row.`}`;

// ---- week grid ----

/** Smallest time of a ride day in the wizard (a ride day of 0 min would count as rest). */
export const RIDE_MIN = 30;
const SLOT_MAX = 360;

/** Ride days (0 = Monday) by number of rides: Monday rests, the long day is Saturday. */
const PATTERNS: Record<number, number[]> = {
  3: [1, 3, 5],
  4: [1, 3, 5, 6],
  5: [1, 2, 3, 5, 6],
  6: [1, 2, 3, 4, 5, 6],
};
/** Relative length of a day: Saturday long, Sunday a bit longer than the weekdays. */
const DAY_WEIGHT = [1, 1, 1, 1, 1, 2, 1.4];

/**
 * A sensible default week from the profile's weekly hours: 3 rides under 3 h, 4 under 5 h,
 * 5 under 10 h, else 6; Monday rests; Saturday is the long day. Times are on the 15-min grid
 * (30–360 min per day) and add up to the hours as closely as that allows.
 */
export function defaultGrid(weeklyHours: number): DaySlot[] {
  const h = Number.isFinite(weeklyHours) ? Math.max(1, weeklyHours) : 6;
  const n = h < 3 ? 3 : h < 5 ? 4 : h < 10 ? 5 : 6;
  const days = PATTERNS[n];
  const total = Math.round((h * 60) / 15) * 15;
  const wsum = days.reduce((s, d) => s + DAY_WEIGHT[d], 0);
  const grid: DaySlot[] = Array.from({ length: 7 }, () => ({ ride: false, minutes: 60 }));
  for (const d of days) {
    const m = Math.round((total * DAY_WEIGHT[d]) / wsum / 15) * 15;
    grid[d] = { ride: true, minutes: Math.min(SLOT_MAX, Math.max(RIDE_MIN, m)) };
  }
  // Put the rounding difference on the long day (then Sunday), within bounds.
  let diff = total - days.reduce((s, d) => s + grid[d].minutes, 0);
  for (const d of [5, 6, ...days]) {
    if (!diff || !grid[d].ride) continue;
    const m = Math.min(SLOT_MAX, Math.max(RIDE_MIN, grid[d].minutes + diff));
    diff -= m - grid[d].minutes;
    grid[d].minutes = m;
  }
  return grid;
}

/** A ride day's time after one stepper press (15-min steps, 30–360). */
export const stepRide = (min: number, dir: 1 | -1) =>
  Math.min(SLOT_MAX, Math.max(RIDE_MIN, Math.round(min / 15) * 15 + dir * 15));

/** Typed time on the grid (30–360), or the old value when unusable. */
export const setRide = (v: number, old: number) =>
  Number.isFinite(v) && v > 0 ? Math.min(SLOT_MAX, Math.max(RIDE_MIN, Math.round(v / 15) * 15)) : old;

/** "You ride now" range and step (h/week). */
export const CURRENT_HOURS_MAX = 25;
export const CURRENT_HOURS_STEP = 0.5;

/** Clamp to 0–25 h on the 0.5 h grid. */
export const clampHours = (h: number) =>
  Math.min(CURRENT_HOURS_MAX, Math.max(0, Math.round((Number.isFinite(h) ? h : 0) / CURRENT_HOURS_STEP) * CURRENT_HOURS_STEP));

/** "You ride now" after one stepper press. */
export const stepHours = (h: number, dir: 1 | -1) => clampHours(clampHours(h) + dir * CURRENT_HOURS_STEP);

/** The wizard's default "you ride now": the larger of the app's last 4 weeks and the profile's hours. */
export const defaultCurrentHours = (recentHours: number | null | undefined, profileHours: number) =>
  clampHours(Math.max(recentHours ?? 0, Number.isFinite(profileHours) ? profileHours : 0));

/** Hint under the "you ride now" field when BikeTo has seen less than that (rides outside the app). */
export function appHoursHint(recentHours: number | null | undefined, currentHours: number): string | null {
  const r = recentHours ?? 0;
  if (r >= currentHours - 0.25) return null;
  return r > 0
    ? `BikeTo has ${hm(r * 60)} per week from your rides of the last 4 weeks.`
    : "BikeTo has no rides from the last 4 weeks.";
}

/** Bar widths (%) for available vs reference time: the larger fills the track. */
export function timeBar(availableMin: number, referenceH: number): { available: number; marker: number } {
  const ref = Math.max(0, referenceH * 60);
  const top = Math.max(availableMin, ref, 1);
  return { available: (availableMin / top) * 100, marker: (ref / top) * 100 };
}

/** "6 h 30" / "45 min". */
export function hm(min: number): string {
  const m = Math.max(0, Math.round(min));
  if (m < 60) return `${m} min`;
  return m % 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")}` : `${m / 60} h`;
}

/** A typed time in minutes: "1 h 30", "1:30", "45 min", "1.5" (hours, up to 6) or "90". */
export function parseHm(text: string): number | null {
  const t = text.trim().toLowerCase().replace(",", ".");
  const m = t.match(/^(\d{1,2})\s*[:h]\s*(\d{1,2})?$/);
  if (m) return Number(m[1]) * 60 + Number(m[2] ?? 0);
  const n = Number(t.replace(/\s*min$/, ""));
  if (!t || !Number.isFinite(n)) return null;
  return n <= 6 && !t.endsWith("min") ? n * 60 : n;
}

// ---- dates ----

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WD = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/** "Mon 23 Nov 2026". */
export function dayLabel(day: Day): string {
  const [y, m, d] = day.split("-").map(Number);
  const wd = (new Date(Date.UTC(y, m - 1, d)).getUTCDay() + 6) % 7;
  return `${WD[wd]} ${d} ${MONTHS[m - 1]} ${y}`;
}

/** "23 Nov" (short, for week bars). */
export function shortDay(day: Day): string {
  const [, m, d] = day.split("-").map(Number);
  return `${d} ${MONTHS[m - 1]}`;
}

export const isDay = (s: string) => /^\d{4}-\d{2}-\d{2}$/.test(s) && !Number.isNaN(Date.parse(`${s}T00:00:00Z`));

/** Move a day by `n`, never before `min`. */
export const stepDay = (day: Day, n: number, min: Day) => {
  const d = shiftDay(day, n);
  return daysBetween(min, d) < 0 ? min : d;
};

// ---- request ----

export interface WizardState {
  goal: Goal;
  start: Day;
  lengthKind: "weeks" | "event";
  weeks: number;
  races: PlanEvent[];
  ftpTests: boolean;
  grid: DaySlot[];
  style: PlanStyle;
  seed: number;
  /** "You ride now" (h/week). */
  currentHours: number;
  /** Minimum rest days per week (1-3); null = Auto (D-53). */
  restDays: number | null;
}

export function buildRequest(s: WizardState): PlanRequest {
  const length: PlanLength = s.lengthKind === "weeks"
    ? { kind: "weeks", weeks: s.weeks }
    : racesLength(s.races);
  return {
    start: s.start,
    length,
    goal: s.goal,
    style: s.style,
    ftpTests: s.ftpTests,
    grid: s.grid.map((d) => ({ ride: d.ride, minutes: d.minutes })),
    seed: s.seed,
    currentHours: clampHours(s.currentHours),
    restDays: s.restDays,
    events: s.lengthKind === "event" ? cleanRaces(s.races) : [],
  };
}

/** A fresh seed (integer below 2^32). */
export const newSeed = () => Math.floor(Math.random() * 2 ** 32);

// ---- preview ----

/** Phase colours, from the zone palette (D-31). */
export const PHASE_COLORS: Record<Phase, string> = {
  base: ZONES[1].color,
  build: ZONES[3].color,
  peak: ZONES[4].color,
  recovery: "var(--outline)",
  taper: "var(--primary)",
};

export interface WeekBar { index: number; start: Day; phase: Phase; tss: number; min: number; /** Of the biggest week (%). */ pct: number }

/** One bar per week. */
export function weekBars(weeks: PlanWeek[]): WeekBar[] {
  const max = Math.max(1, ...weeks.map((w) => w.targetTss));
  return weeks.map((w) => ({ index: w.index, start: w.start, phase: w.phase, tss: w.targetTss, min: w.targetMin, pct: (w.targetTss / max) * 100 }));
}

/** Phases present, in plan order (for the legend). */
export function phasesIn(weeks: PlanWeek[]): Phase[] {
  const out: Phase[] = [];
  for (const w of weeks) if (!out.includes(w.phase)) out.push(w.phase);
  return out;
}

/** Totals of a preview. */
export function planTotals(weeks: PlanWeek[]): { weeks: number; tss: number; min: number; avgTss: number; avgMin: number } {
  const tss = weeks.reduce((s, w) => s + w.targetTss, 0);
  const min = weeks.reduce((s, w) => s + w.targetMin, 0);
  const n = weeks.length;
  return { weeks: n, tss, min, avgTss: n ? tss / n : 0, avgMin: n ? min / n : 0 };
}
