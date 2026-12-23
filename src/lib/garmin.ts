// Typed wrappers around the Garmin commands and the `garmin:sync` event (src-tauri/src/garmin.rs,
// D-42), plus the pure display/trigger logic (tested in garmin.test.ts).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Activity } from "./activities";
import { ago, dayMonthYear } from "./format";
import { tzOffsetMin } from "./analytics";

export interface SyncReport {
  at: number;
  imported: number;
  linked: number;
  rpeSet: number;
  /** Rides that got another bike from their Garmin gear. */
  bikesSet?: number;
  /** Set when the rider weight changed. */
  weightKg: number | null;
  /** Thresholds Garmin changed, readable ("FTP 290 W from Garmin"). */
  thresholds?: string[];
  /** `orphans`: old BikeTo workouts without a link (left after a wipe), deleted from Garmin. */
  calendar: { created: number; updated: number; removed: number; orphans: number };
  /** Per step, readable. */
  errors: string[];
}

/** The full history import (D-42); `finishedAt` null = running, or stopped before the end. */
export interface HistoryState { startedAt: number; finishedAt: number | null; imported: number; skipped: number; failed: number;
  /** Past FTP, max HR and LTHR values found. */ thresholds?: number }
/** `garmin:history` payload: `total` is 0 while Garmin's list is being read. */
export interface HistoryProgress { listed: number; done: number; total: number }

export interface GarminStatus {
  connected: boolean;
  displayName: string | null;
  authExpired: boolean;
  connectedAt: number | null;
  lastSyncAt: number | null;
  lastResult: SyncReport | null;
  pushCalendar: boolean;
  syncing: boolean;
  /** The last full history import. */
  history: HistoryState | null;
  historyRunning: boolean;
  /** Signed in, but Garmin sync runs on this other device (D-45); null when this device owns it or not connected. */
  otherDevice: string | null;
}

export interface Readiness { day: string; score: number; level: string }

/** `garmin:sync` payload: `{ running: true }` at start, `{ running: false, report }` at the end. */
export interface SyncEvent { running: boolean; report?: SyncReport | null }

export const garminStatus = () => invoke<GarminStatus>("garmin_status");
/** Desktop: sign in in a separate window; resolves once signed in. */
export const garminConnectWindow = () => invoke<GarminStatus>("garmin_connect_window");
/** In-app sign-in: this view goes to Garmin's page and comes back with `?garminTicket=`. */
export const garminConnectInline = () => invoke<void>("garmin_connect_inline");
export const garminLoginTicket = (ticket: string) => invoke<GarminStatus>("garmin_login_ticket", { ticket });
export const garminDisconnect = () => invoke<GarminStatus>("garmin_disconnect");
export const garminOptionsSet = (o: { pushCalendar: boolean }) =>
  invoke<GarminStatus>("garmin_options_set", { pushCalendar: o.pushCalendar });
/** Import everything older than the regular pull. Resolves when done; rejects with the reason it stopped early. */
export const historyImport = () => invoke<HistoryState>("garmin_history_import", { tzOffsetMin: tzOffsetMin() });
/** A bike of the rider's Garmin gear, and the BikeTo bike it is matched to (D-60). */
export interface GarminBike { uuid: string; name: string; retired: boolean; bikeId: string | null }
/** Asks Garmin. */
export const gearList = () => invoke<GarminBike[]>("garmin_gear_list");
export const gearSet = (uuid: string, bikeId: string | null) => invoke<void>("garmin_gear_set", { uuid, bikeId });
/** Cached readiness for a day ("YYYY-MM-DD"), or null. */
export const garminReadiness = (day: string) => invoke<Readiness | null>("garmin_readiness", { day });

export const onGarminSync = (f: (e: SyncEvent) => void): Promise<UnlistenFn> =>
  listen<SyncEvent>("garmin:sync", (e) => f(e.payload));

export const onHistoryProgress = (f: (p: HistoryProgress) => void): Promise<UnlistenFn> =>
  listen<HistoryProgress>("garmin:history", (e) => f(e.payload));

/**
 * The in-app sign-in reloads the app with `?garminTicket=ST-…`. Called once at startup: strips
 * the ticket from the URL and finishes the sign-in. Null when there is no ticket.
 */
export function takeTicketFromUrl(): Promise<GarminStatus> | null {
  const url = new URL(window.location.href);
  const ticket = url.searchParams.get("garminTicket");
  if (!ticket) return null;
  url.searchParams.delete("garminTicket");
  window.history.replaceState(null, "", url.toString());
  return garminLoginTicket(ticket);
}

/** Set by `main.ts` when the app came back from the in-app sign-in; Settings shows its result. */
export const pendingLogin: { promise: Promise<GarminStatus> | null } = { promise: null };

// ---- pure logic ----

const HOUR = 3_600_000;
/** Activities are pulled from 90 days before connecting (D-42). */
export const PULL_BACK_MS = 90 * 24 * HOUR;

/** Sync at app start: connected (sign-in valid), no ride, and never synced or more than 1 h ago. */
export function shouldSyncAtStart(s: GarminStatus | null, riding: boolean, now: number = Date.now()): boolean {
  if (!s || !s.connected || s.authExpired || s.otherDevice || s.syncing || riding) return false;
  return s.lastSyncAt == null || now - s.lastSyncAt > HOUR;
}

/** "Connected as Jane" / "Connected" / "Sign-in expired" / "Not connected". */
export function statusLine(s: GarminStatus | null): string {
  if (!s) return "—";
  if (!s.connected) return "Not connected";
  if (s.authExpired) return "Sign-in expired";
  return s.displayName ? `Connected as ${s.displayName}` : "Connected";
}

/** "2 imported, weight 66.0 kg, calendar +3 −1", or "nothing new". */
export function reportSummary(r: SyncReport): string {
  const parts: string[] = [];
  if (r.imported) parts.push(`${r.imported} imported`);
  if (r.linked) parts.push(`${r.linked} matched`);
  if (r.rpeSet) parts.push(`${r.rpeSet} RPE`);
  if (r.bikesSet) parts.push(`${r.bikesSet} bike${r.bikesSet === 1 ? "" : "s"} set`);
  if (r.weightKg != null) parts.push(`weight ${r.weightKg.toFixed(1)} kg`);
  parts.push(...(r.thresholds ?? []));
  const c = r.calendar;
  const cal = [c.created ? `+${c.created}` : "", c.updated ? `~${c.updated}` : "", c.removed ? `−${c.removed}` : ""].filter(Boolean);
  if (cal.length) parts.push(`calendar ${cal.join(" ")}`);
  if (c.orphans) parts.push(`${c.orphans} old BikeTo workout${c.orphans === 1 ? "" : "s"} removed`);
  return parts.length ? parts.join(", ") : "nothing new";
}

/** "Last sync 12 min ago: 2 imported, …", "Syncing…" or "Not synced yet" (empty when another device runs it). */
export function syncLine(s: GarminStatus | null, now: number = Date.now()): string {
  if (!s?.connected || s.otherDevice) return "";
  if (s.syncing) return "Syncing…";
  if (s.lastSyncAt == null) return "Not synced yet";
  const when = `Last sync ${ago(s.lastSyncAt, now)}`;
  if (!s.lastResult) return when;
  return s.lastResult.errors.length ? `${when}, with errors` : `${when}: ${reportSummary(s.lastResult)}`;
}

/** Where the full history import stands; empty before the first. */
export function historyLine(s: GarminStatus | null): string {
  const h = s?.history;
  if (!h) return "";
  const n = `${h.imported} ${h.imported === 1 ? "activity" : "activities"}`;
  if (h.finishedAt == null) return `Not finished: ${n} imported so far`;
  const bad = h.failed ? `, ${h.failed} could not be read` : "";
  const past = h.thresholds ? `, ${h.thresholds} past FTP and heart rate ${h.thresholds === 1 ? "value" : "values"}` : "";
  const when = dayMonthYear(h.finishedAt);
  return h.imported ? `Full history imported (${when}, ${n}${past}${bad})` : `Full history up to date (${when}${past}${bad})`;
}

export function importLabel(s: GarminStatus | null): string {
  if (!s?.history) return "Import full history…";
  return s.history.finishedAt == null ? "Continue the import…" : "Import again…";
}

export function historyProgress(p: HistoryProgress | null): { pct: number; text: string } {
  if (!p) return { pct: 0, text: "Starting…" };
  if (!p.total) return { pct: 0, text: `Reading Garmin's list… ${p.listed}` };
  return { pct: Math.round((p.done / p.total) * 100), text: `${p.done} / ${p.total}` };
}

/** "Pulls all sports since 25 Aug 2026; latest weight replaces the rider weight". */
export function pullHint(s: GarminStatus | null): string {
  const since = s?.connectedAt != null ? ` since ${dayMonthYear(s.connectedAt - PULL_BACK_MS)}` : " from 90 days before connecting";
  return `Pulls all sports${since}; latest weight replaces the rider weight`;
}

/** Badge for a ride row / the Activity screen: pulled from Garmin, linked to a Garmin activity, or none. */
export function garminBadge(a: Pick<Activity, "source" | "garminId">): "garmin" | "onGarmin" | null {
  if (a.source === "garmin") return "garmin";
  return a.garminId != null ? "onGarmin" : null;
}

/** "LOW" → "Low", "VERY_HIGH" → "Very high". */
export function levelLabel(level: string): string {
  const t = level.trim().replace(/_/g, " ").toLowerCase();
  return t ? t[0].toUpperCase() + t.slice(1) : "";
}

/** "Garmin readiness 25, Low". */
export function readinessLine(r: Readiness): string {
  const level = levelLabel(r.level);
  return `Garmin readiness ${Math.round(r.score)}${level ? `, ${level}` : ""}`;
}
