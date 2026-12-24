// Training profile (D-32): types mirroring velo_core::profile (camelCase JSON), the option
// lists shown in Settings and in the generator's setup steps, and the pure helpers behind
// them (tested in training.test.ts). Stored in `settings/training` via `training_set`.
import { invoke } from "@tauri-apps/api/core";
import { DEFAULT_EQUIPMENT, type Equipment } from "./equipment";

export type Experience = "none" | "underOne" | "oneToThree" | "threePlus";
export type Goal =
  | "raiseFtp" | "longRides" | "climbing" | "crits" | "timeTrial" | "gravelMtb" | "maintainFitness" | "generalFitness";
export type RiderType = "allRounder" | "climber" | "sprinter" | "rouleur" | "puncheur" | "diesel";
export type WeakSpot = "sprint" | "vo2max" | "sustainedPower" | "endurance" | "surges" | "highCadence" | "lowCadence";

export interface TrainingProfile {
  /** 2–20 h, 0.5 h steps. */
  weeklyHours: number;
  experience: Experience;
  goal: Goal;
  riderType: RiderType;
  /** At most 3, no duplicates. */
  weakSpots: WeakSpot[];
  /** Short high-cadence drills in recovery / endurance rides. */
  cadenceDrills: boolean;
  /** Strength sessions in the plan (D-63). */
  strength: boolean;
  /** What they are done with; null until the rider says. */
  equipment: Equipment | null;
}

/** `settings/training`. */
export interface TrainingSettings extends TrainingProfile { updatedAt: number }

export const HOURS_MIN = 2;
export const HOURS_MAX = 20;
export const MAX_WEAK_SPOTS = 3;

/** Same as `TrainingProfile::default()` in Rust. */
export const DEFAULT_TRAINING: TrainingProfile = {
  weeklyHours: 6,
  experience: "oneToThree",
  goal: "generalFitness",
  riderType: "allRounder",
  weakSpots: [],
  cadenceDrills: false,
  strength: true,
  equipment: null,
};

interface Opt<T> { value: T; label: string; hint: string }

export const EXPERIENCES: { value: Experience; label: string }[] = [
  { value: "none", label: "New" },
  { value: "underOne", label: "< 1 year" },
  { value: "oneToThree", label: "1–3 years" },
  { value: "threePlus", label: "3+ years" },
];

export const GOALS: Opt<Goal>[] = [
  { value: "raiseFtp", label: "Raise FTP", hint: "Sweet spot, threshold and VO2max to lift your 1-hour power" },
  { value: "longRides", label: "Long rides", hint: "Endurance, tempo and durability for hours in the saddle" },
  { value: "climbing", label: "Climbing", hint: "Threshold, sweet spot and low-cadence strength" },
  { value: "crits", label: "Crits", hint: "VO2max, anaerobic power and repeated surges" },
  { value: "timeTrial", label: "Time trial", hint: "Threshold, sweet spot and long tempo efforts" },
  { value: "gravelMtb", label: "Gravel / MTB", hint: "Over-unders, surges, torque and long endurance" },
  { value: "maintainFitness", label: "Maintain fitness", hint: "A balanced mix at a slightly lower dose" },
  { value: "generalFitness", label: "General fitness", hint: "A varied mix of everything" },
];

export const RIDER_TYPES: Opt<RiderType>[] = [
  { value: "allRounder", label: "All-rounder", hint: "No marked strength or weakness" },
  { value: "climber", label: "Climber", hint: "Light and strong on long climbs" },
  { value: "sprinter", label: "Sprinter", hint: "Explosive: wins the bunch kick" },
  { value: "rouleur", label: "Rouleur / TT", hint: "Strong on the flat and against the clock" },
  { value: "puncheur", label: "Puncheur", hint: "Punchy on short, steep efforts of a few minutes" },
  { value: "diesel", label: "Diesel", hint: "Steady for hours, slow to answer changes of pace" },
];

export const WEAK_SPOTS: Opt<WeakSpot>[] = [
  { value: "sprint", label: "Sprint", hint: "10–30 s all-out" },
  { value: "vo2max", label: "Short climbs (VO2max)", hint: "2–6 min hard efforts" },
  { value: "sustainedPower", label: "Sustained power", hint: "10–60 min at threshold" },
  { value: "endurance", label: "Endurance", hint: "Staying strong late in long rides" },
  { value: "surges", label: "Repeated surges", hint: "Accelerations again and again" },
  { value: "highCadence", label: "High cadence", hint: "Spinning fast and smooth" },
  { value: "lowCadence", label: "Low-cadence torque", hint: "Pushing big gears on steep or rough ground" },
];

const labelOf = <T>(list: { value: T; label: string }[], v: T) => list.find((o) => o.value === v)?.label ?? String(v);
export const goalLabel = (g: Goal) => labelOf(GOALS, g);
export const riderTypeLabel = (r: RiderType) => labelOf(RIDER_TYPES, r);
export const weakSpotLabel = (w: WeakSpot) => labelOf(WEAK_SPOTS, w);
export const experienceLabel = (e: Experience) => labelOf(EXPERIENCES, e);

/** Hours on the 0.5 h grid within 2–20 (a bad value gives the default). */
export function clampHours(h: number): number {
  if (!Number.isFinite(h)) return DEFAULT_TRAINING.weeklyHours;
  return Math.min(HOURS_MAX, Math.max(HOURS_MIN, Math.round(h * 2) / 2));
}

/** One −/+ step of 0.5 h. */
export const stepHours = (h: number, dir: 1 | -1) => clampHours(h + dir * 0.5);

/** Toggle a weak spot; adding a 4th is refused (the list comes back unchanged). */
export function toggleWeakSpot(list: WeakSpot[], w: WeakSpot): WeakSpot[] {
  if (list.includes(w)) return list.filter((x) => x !== w);
  if (list.length >= MAX_WEAK_SPOTS) return list;
  return [...list, w];
}

/** Same cleanup as Rust's `TrainingProfile::sanitized` (and fills missing fields). */
export function sanitize(p: Partial<TrainingProfile> | null | undefined): TrainingProfile {
  const t = { ...DEFAULT_TRAINING, ...(p ?? {}) };
  const spots: WeakSpot[] = [];
  for (const w of t.weakSpots ?? []) {
    if (WEAK_SPOTS.some((o) => o.value === w) && !spots.includes(w) && spots.length < MAX_WEAK_SPOTS) spots.push(w);
  }
  return { ...t, weeklyHours: clampHours(t.weeklyHours), weakSpots: spots, cadenceDrills: !!t.cadenceDrills, strength: !!t.strength, equipment: t.equipment ? { ...DEFAULT_EQUIPMENT, ...t.equipment } : null };
}

// ---- setup steps (generator wizard) ----

export const WIZARD_STEPS = [
  { id: "time", title: "Time and experience" },
  { id: "goal", title: "Your goal" },
  { id: "rider", title: "Rider type and weak spots" },
  { id: "drills", title: "Cadence drills" },
] as const;
export type WizardStepId = (typeof WIZARD_STEPS)[number]["id"];

/** Why a step can't be left with Next yet, or null when it is complete. */
export function stepProblem(step: number, p: TrainingProfile): string | null {
  switch (WIZARD_STEPS[step]?.id) {
    case "time":
      if (!(p.weeklyHours >= HOURS_MIN && p.weeklyHours <= HOURS_MAX)) return `Hours must be ${HOURS_MIN}–${HOURS_MAX}`;
      if (!EXPERIENCES.some((e) => e.value === p.experience)) return "Choose your experience";
      return null;
    case "goal":
      return GOALS.some((g) => g.value === p.goal) ? null : "Choose a goal";
    case "rider":
      if (!RIDER_TYPES.some((r) => r.value === p.riderType)) return "Choose a rider type";
      return p.weakSpots.length > MAX_WEAK_SPOTS ? `Pick at most ${MAX_WEAK_SPOTS} weak spots` : null;
    case "drills":
      return null;
    default:
      return "No such step";
  }
}

/** Next step index, or "done" after the last one; stays put while the step has a problem. */
export function nextStep(step: number, p: TrainingProfile): number | "done" {
  if (stepProblem(step, p)) return step;
  return step + 1 >= WIZARD_STEPS.length ? "done" : step + 1;
}

export const prevStep = (step: number) => Math.max(0, step - 1);

/** Hours as "6 h" / "7.5 h". */
export const hoursText = (h: number) => `${Number.isInteger(h) ? h : h.toFixed(1)} h`;

/** One compact line: "6 h/week, 1–3 years, Raise FTP, All-rounder, weak: Sprint, drills on". */
export function profileSummary(p: TrainingProfile): string {
  const parts = [
    `${hoursText(p.weeklyHours)}/week`,
    experienceLabel(p.experience),
    goalLabel(p.goal),
    riderTypeLabel(p.riderType),
  ];
  if (p.weakSpots.length) parts.push(`weak: ${p.weakSpots.map(weakSpotLabel).join(", ")}`);
  parts.push(p.cadenceDrills ? "cadence drills on" : "no cadence drills");
  return parts.join(", ");
}

/** The collapsed Settings row: "Crits, Climber, 9.5 h/week". */
export const profileHeadline = (p: TrainingProfile): string =>
  [goalLabel(p.goal), riderTypeLabel(p.riderType), `${hoursText(p.weeklyHours)}/week`].join(", ");

/** The profile part of a stored record. */
export const profileOf = (t: TrainingSettings): TrainingProfile =>
  sanitize({
    weeklyHours: t.weeklyHours, experience: t.experience, goal: t.goal, riderType: t.riderType,
    weakSpots: t.weakSpots, cadenceDrills: t.cadenceDrills, strength: t.strength, equipment: t.equipment,
  });

export const setTraining = (profile: TrainingProfile) => invoke<TrainingSettings>("training_set", { profile });
