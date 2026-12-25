// Typed wrappers around the WebDAV sync and backup commands and the `sync:webdav` / `sync:progress`
// events (src-tauri/src/sync.rs, backup.rs; D-45), plus the pure display and
// trigger logic (tested in sync.test.ts).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { tzOffsetMin } from "./analytics";
import { ago } from "./format";
import type { GarminStatus, SyncReport as GarminReport } from "./garmin";

export type { GarminReport };

/** One WebDAV run. */
export interface SyncReport {
  at: number;
  pulled: number;
  pushed: number;
  fitPulled: number;
  fitPushed: number;
  /** Duplicates tombstoned + extra plans deleted by the post-pull rules (D-48). */
  merged: number;
  /** "Pull: …", "Push: …", "FIT: …". */
  errors: string[];
  /** The connection was lost: files are left for the next sync. */
  interrupted: boolean;
  /** The rider stopped it: it doesn't start again by itself. */
  stopped?: boolean;
}

export interface SyncStatus {
  configured: boolean;
  url: string | null;
  user: string | null;
  folder: string | null;
  deviceName: string;
  lastSyncAt: number | null;
  lastResult: SyncReport | null;
  syncing: boolean;
  authFailed: boolean;
}

export interface RestoreReport {
  /** Record files read. */
  records: number;
  /** Newer than local, written. */
  applied: number;
  /** FIT files added (only when missing locally). */
  fit: number;
  merged: number;
  errors: string[];
}

export type GarminMode = "ifDue" | "always" | "never";

export interface SyncAllResult { webdav: SyncReport | null; garmin: GarminReport | null }

export interface SyncConfig { url: string; user: string; password: string; folder: string }

/** `sync:webdav` payload: `{ running: true }` at start, `{ running: false, report }` at the end. */
export interface SyncEvent { running: boolean; report?: SyncReport | null }
/** `sync:progress` payload, during pushes/fetches of more than 20 files. */
export interface SyncProgress { done: number; total: number }

export const syncStatus = () => invoke<SyncStatus>("sync_status");
/** Tests the connection before saving; rejects with a readable line ("Wrong user or app password", …). */
export const syncConfigure = (c: SyncConfig) =>
  invoke<SyncStatus>("sync_configure", { url: c.url, user: c.user, password: c.password, folder: c.folder });
/** Forgets the server and the sync index; local data stays. */
/** Stop the run under way; `sync:webdav` says when it has. */
export const syncStop = () => invoke<void>("sync_stop");
export const syncDisconnect = () => invoke<SyncStatus>("sync_disconnect");
export const syncDeviceNameSet = (name: string) => invoke<SyncStatus>("sync_device_name_set", { name });
/** WebDAV (if configured), then Garmin per `garmin`, then a WebDAV push if Garmin changed anything. Refused during a ride. */
export const syncAll = (garmin: GarminMode) => invoke<SyncAllResult>("sync_all", { garmin, tzOffsetMin: tzOffsetMin() });
/** This device becomes the one that runs Garmin sync (D-45). */
export const garminTakeOver = () => invoke<GarminStatus>("garmin_take_over");
/** Save dialog; resolves to the saved path/URI, or null when cancelled. */
export const backupExport = () => invoke<string | null>("backup_export");
/** Open dialog; merges the backup (newest wins). Null when cancelled. */
export const backupRestore = () => invoke<RestoreReport | null>("backup_restore");

export const onSyncWebdav = (f: (e: SyncEvent) => void): Promise<UnlistenFn> =>
  listen<SyncEvent>("sync:webdav", (e) => f(e.payload));
export const onSyncProgress = (f: (p: SyncProgress) => void): Promise<UnlistenFn> =>
  listen<SyncProgress>("sync:progress", (e) => f(e.payload));

// ---- pure logic ----

/** Coming back to the foreground syncs when the last WebDAV sync is older than this. */
export const FOCUS_SYNC_MS = 60_000;
export const DEFAULT_FOLDER = "BikeTo";

/** Back to the foreground: configured, sign-in fine, not syncing, no ride, and the last sync > 60 s ago or cut short. */
export function shouldSyncOnFocus(s: SyncStatus | null, riding: boolean, now: number = Date.now()): boolean {
  if (!s || !s.configured || s.authFailed || s.syncing || s.lastResult?.stopped || riding) return false;
  return s.lastSyncAt == null || !!s.lastResult?.interrupted || now - s.lastSyncAt > FOCUS_SYNC_MS;
}

/** "https://cloud.example.com/remote.php/…" → "cloud.example.com"; what was typed when it isn't a URL. */
export function hostOf(url: string | null | undefined): string {
  const t = (url ?? "").trim();
  if (!t) return "";
  try {
    return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : `https://${t}`).host || t;
  } catch {
    return t;
  }
}

/** "Synced with cloud.example.com as jane, BikeTo", or "Not set up". */
export function statusLine(s: SyncStatus | null): string {
  if (!s?.configured) return "Not set up";
  const host = hostOf(s.url);
  const who = s.user ? ` as ${s.user}` : "";
  const folder = s.folder ? `, ${s.folder}` : "";
  return `Synced with ${host || "server"}${who}${folder}`;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** "12 pulled, 4 pushed, 2 FIT files, 1 merged", or "nothing new". */
export function reportSummary(r: SyncReport): string {
  const parts: string[] = [];
  if (r.pulled) parts.push(`${r.pulled} pulled`);
  if (r.pushed) parts.push(`${r.pushed} pushed`);
  const fit = r.fitPulled + r.fitPushed;
  if (fit) parts.push(plural(fit, "FIT file"));
  if (r.merged) parts.push(`${r.merged} merged`);
  return parts.length ? parts.join(", ") : "nothing new";
}

/** "Last sync 3 min ago: 12 pulled, 4 pushed", "…, with errors", "Wrong password", "Syncing…", "Not synced yet". */
export function syncLine(s: SyncStatus | null, now: number = Date.now()): string {
  if (!s?.configured) return "";
  if (s.syncing) return "Syncing…";
  if (s.authFailed) return "Wrong password";
  if (s.lastSyncAt == null) return "Not synced yet";
  const when = `Last sync ${ago(s.lastSyncAt, now)}`;
  if (!s.lastResult) return when;
  if (s.lastResult.stopped) return `Stopped ${ago(s.lastSyncAt, now)}. Sync now goes on from there`;
  return s.lastResult.errors.length ? `${when}, with errors` : `${when}: ${reportSummary(s.lastResult)}`;
}

/** The run brought data in: screens reload (pulled records, merged duplicates/plans, fetched FIT). */
export const changedData = (r: SyncReport | null | undefined): boolean =>
  !!r && r.pulled + r.merged + r.fitPulled > 0;

/** Progress bar width in percent (0–100). */
export function progressPct(p: SyncProgress | null): number {
  if (!p || p.total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((p.done / p.total) * 100)));
}

/** Device name as `sync_device_name_set` takes it (1–40 chars, trimmed), or null when invalid. */
export function cleanDeviceName(name: string): string | null {
  const t = name.trim();
  return t.length >= 1 && t.length <= 40 ? t : null;
}

/** "Restored 12 of 40 records, 2 FIT files, 1 merged", "Nothing newer in this backup (40 records)". */
export function restoreSummary(r: RestoreReport): string {
  const extra: string[] = [];
  if (r.fit) extra.push(plural(r.fit, "FIT file"));
  if (r.merged) extra.push(`${r.merged} merged`);
  let line: string;
  if (r.applied) line = `Restored ${r.applied} of ${plural(r.records, "record")}`;
  else if (extra.length) line = `No newer records (${plural(r.records, "record")} read)`;
  else line = `Nothing newer in this backup (${plural(r.records, "record")})`;
  if (extra.length) line += `, ${extra.join(", ")}`;
  if (r.errors.length) line += `; ${plural(r.errors.length, "error")}`;
  return line;
}
