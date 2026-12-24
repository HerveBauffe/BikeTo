// App settings (Settings page). Everything lives in the database records
// `settings/rider`, `settings/preferences` and `settings/controls` (see settings.rs);
// Rust loads what the ride engine needs at startup. Only the theme stays per device in
// localStorage. FTP/weight from the pre-storage localStorage cache are migrated once.
import * as ride from "../ride";
import { setBindings, setIntensityStep } from "../input";
import { reconcileRider } from "../rider";
import * as api from "../settings";
import { applyZoneTable, zoneLimits } from "../chart";
import { DEFAULT_APP_TABLE, gatewayButtons, isDefaultAppTable, resolveAppTable, type AppTable } from "../gateway";
import type { ButtonTable, Preferences, Rider } from "../settings";
import { DEFAULT_TRAINING, profileOf, sanitize, setTraining, type TrainingProfile } from "../training";
import { setHrZones, type HrZoneModel } from "../hrZones";
import { applyThresholdRanges } from "../thresholds";
import { goalsSet, type Goals, type GoalsInput } from "../analytics";

const KEY = "biketo.settings";

type Theme = "dark" | "light";
const RIDER_DEFAULTS: Rider = { ftpW: 200, weightKg: 75, maxHr: null, restingHr: null, birthYear: null, lthrBpm: null };

function loadTheme(): Theme {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}").theme === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

export const settings = $state({
  ...RIDER_DEFAULTS,
  theme: loadTheme(),
  prefs: { ...api.DEFAULT_PREFERENCES } as Preferences,
  /** The ride button remap (D-36: the controller works only during a ride). */
  buttons: api.defaultTable() as ButtonTable,
  /** What they send to another app (D-67). */
  appButtons: { ...DEFAULT_APP_TABLE } as AppTable,
  /** Upper bounds of Z1–Z5 (D-29), from Rust once loaded. */
  zoneLimits: zoneLimits(),
  /** Training profile (D-32); defaults until set. */
  training: { ...DEFAULT_TRAINING } as TrainingProfile,
  /** The training profile was stored at least once (else the generator offers its setup). */
  trainingSet: false,
  /** Weekly goals (D-33, `settings/goals`); null until set. */
  goals: null as Goals | null,
  /** HR zone model (D-51); null = the defaults (% HR reserve). */
  hrZones: null as HrZoneModel | null,
  /** Settings came from the database (false in a plain browser or before init). */
  loaded: false,
});

export function applyTheme() {
  if (settings.theme === "light") document.documentElement.dataset.theme = "light";
  else delete document.documentElement.dataset.theme;
  (globalThis as { BikeToPhone?: { theme(light: boolean): void } }).BikeToPhone?.theme(settings.theme === "light");
}

/** The theme is the only setting kept in localStorage (per device). */
export function saveTheme() {
  localStorage.setItem(KEY, JSON.stringify({ theme: settings.theme }));
  applyTheme();
}

const riderOf = (): Rider => ({
  ftpW: settings.ftpW,
  weightKg: settings.weightKg,
  maxHr: settings.maxHr,
  restingHr: settings.restingHr,
  birthYear: settings.birthYear,
  lthrBpm: settings.lthrBpm,
});

function applyRider(r: Rider & { hrZones?: HrZoneModel | null }) {
  settings.hrZones = r.hrZones ?? null;
  settings.ftpW = r.ftpW;
  settings.weightKg = r.weightKg;
  settings.maxHr = r.maxHr ?? null;
  settings.restingHr = r.restingHr ?? null;
  settings.birthYear = r.birthYear ?? null;
  settings.lthrBpm = r.lthrBpm ?? null;
}

/** Store the rider fields (FTP/weight apply from the next ride load; FTP and HR anchors from `opts.from`, default today). Fields left out keep their current value. */
export async function saveRider(r: Partial<Rider> = {}, opts: { from?: string; source?: "manual" | "ftpTest" } = {}) {
  applyRider(await api.setRider({ ...riderOf(), ...r }, opts.from ?? null, opts.source ?? null));
}

/** Re-read the rider after a history change (the current values are the history's today). */
export async function refreshRider() {
  const all = await api.getAll();
  if (all.rider) applyRider(all.rider);
}

/** Store a preferences change; ride fields apply from the next ride load. */
export async function savePreferences(patch: Partial<Preferences>) {
  const next = { ...settings.prefs, ...patch };
  settings.prefs = next;
  setIntensityStep(next.intensityStepPct);
  const stored = await api.setPreferences(next);
  settings.prefs = stored;
  setIntensityStep(stored.intensityStepPct);
}

function applyButtons(table: ButtonTable) {
  settings.buttons = table;
  setBindings(table);
}

/** Store the ride remap and apply it. Refused, unchanged, if it would leave the ride menu unreachable. */
export async function saveButtonTable(table: ButtonTable) {
  const problem = api.remapProblem(table);
  if (problem) throw new Error(problem);
  applyButtons({ ...table });
  await storeButtons();
}

/** Store the table for another app; the gateway follows if it runs. */
export async function saveAppTable(table: AppTable) {
  settings.appButtons = { ...table };
  await storeButtons();
  await gatewayButtons(settings.appButtons);
}

const storeButtons = () =>
  api.setControls({
    ...api.toStored(settings.buttons),
    ...(isDefaultAppTable(settings.appButtons) ? {} : { app: { ...settings.appButtons } as Record<string, string> }),
  });

/** Store the training profile (used by the generator from the next Generate). */
export async function saveTraining(p: TrainingProfile) {
  settings.training = sanitize(p);
  const stored = await setTraining(settings.training);
  settings.training = profileOf(stored);
  settings.trainingSet = true;
}

/** Store the weekly goals (a null or 0 target clears it). */
export async function saveGoals(g: GoalsInput) {
  settings.goals = await goalsSet(g);
}

/** Before a ride loads: make sure the engine has the current FTP/weight (also stored). */
export async function pushRideSettings() {
  if (settings.loaded) await ride.setSettings(settings.ftpW, settings.weightKg);
}

/** At startup: load everything from the database, migrating the legacy local FTP/weight once. */
export async function initSettings() {
  let local: Partial<Rider> | null = null;
  try {
    local = JSON.parse(localStorage.getItem(KEY) ?? "null");
  } catch {
    /* unreadable: ignore */
  }
  const all = await api.getAll();
  applyZoneTable(all.zones);
  applyThresholdRanges(all.thresholdRanges);
  settings.zoneLimits = zoneLimits();
  const { apply, push } = reconcileRider(all.rider, local, RIDER_DEFAULTS);
  if (apply && all.rider) applyRider(all.rider);
  if (push) await saveRider({ ...RIDER_DEFAULTS, ...push });
  settings.prefs = all.preferences;
  setIntensityStep(all.preferences.intensityStepPct);
  applyButtons(api.resolveBindings(all.controls?.buttons));
  settings.appButtons = resolveAppTable(all.controls?.buttons.app);
  if (all.training) {
    settings.training = profileOf(all.training);
    settings.trainingSet = true;
  }
  settings.goals = all.goals ?? null;
  settings.loaded = true;
  // Only the theme stays local from now on.
  saveTheme();
}

/** Old name, used by App. */
export const initRiderSettings = initSettings;

/** Store the HR zone model (null = defaults); Rust re-bins the activities with HR (D-51). */
export async function saveHrZones(z: HrZoneModel | null) {
  applyRider(await setHrZones(z));
}
