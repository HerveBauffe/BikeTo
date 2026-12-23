// Garmin Connect (D-42): the connection status and whether a Garmin run is going on.
// The sync triggers (app start, after a saved ride, back to the foreground) live in the sync store
// (`sync.svelte.ts`, D-45), which runs `sync_all` (WebDAV, then Garmin). Listeners are installed
// once by App (`startGarminListeners`); screens that show activities, sessions, the rider weight
// or Today reload through `onGarminSynced`, which also fires after a WebDAV run that brought data in.
import * as api from "../garmin";
import type { GarminStatus, HistoryProgress, SyncReport } from "../garmin";
import { session } from "./session.svelte";
import { settings } from "./settings.svelte";

export const garmin = $state({
  status: null as GarminStatus | null,
  /** A sync run is going on (from the `garmin:sync` event, or our own call). */
  syncing: false,
  /** The full history import is going on. */
  importing: false,
  importProgress: null as HistoryProgress | null,
  /** Why the last import of this launch stopped early. */
  importNote: "",
});

type Synced = (r: SyncReport | null) => void;
const subscribers = new Set<Synced>();

/** Called after each Garmin run ends and after a WebDAV run that changed local data; returns the remover. */
export function onGarminSynced(f: Synced): () => void {
  subscribers.add(f);
  return () => {
    subscribers.delete(f);
  };
}

/** Tell the screens that synced data arrived (Garmin report, or null after a WebDAV pull). */
export function notifySynced(report: SyncReport | null = null) {
  subscribers.forEach((f) => f(report));
}

/** A ride is loaded and not finished: no sync (the Rust side refuses it too). */
export const riding = () => !!session.info && session.state?.status !== "finished";

export async function refreshGarmin(): Promise<GarminStatus | null> {
  try {
    const s = await api.garminStatus();
    garmin.status = s;
    garmin.syncing = s.syncing;
    garmin.importing = s.historyRunning;
    return s;
  } catch {
    return garmin.status; // no backend (plain browser)
  }
}

/** Store a status returned by a command (sign-in, options, disconnect, take over). */
export function setGarminStatus(s: GarminStatus) {
  garmin.status = s;
  garmin.syncing = s.syncing;
}

/** Garmin will run in this sync (signed in, valid, owned by this device). */
export const garminRuns = () => {
  const s = garmin.status;
  return !!s?.connected && !s.authExpired && !s.otherDevice;
};

function ended(report: SyncReport | null) {
  // The rider weight may have been replaced by Garmin's newest weigh-in.
  if (report?.weightKg != null) settings.weightKg = report.weightKg;
  notifySynced(report);
}

/** Import the full Garmin history. It goes on when the screen that started it is left. */
export async function importHistory(): Promise<void> {
  if (garmin.importing) return;
  garmin.importing = true;
  garmin.importProgress = null;
  garmin.importNote = "";
  try {
    await api.historyImport();
  } catch (e) {
    garmin.importNote = String(e);
  }
  garmin.importing = false;
  garmin.importProgress = null;
  await refreshGarmin();
  notifySynced();
}

export function startGarminListeners(): () => void {
  const unlisten = [
    api.onHistoryProgress((p) => {
      garmin.importing = true; // also after the view was reloaded during an import
      garmin.importProgress = p;
      if (p.total && p.done === p.total) setTimeout(() => void refreshGarmin(), 2000);
    }),
    api.onGarminSync((e) => {
      garmin.syncing = e.running;
      if (garmin.status) garmin.status = { ...garmin.status, syncing: e.running };
      if (!e.running) {
        void refreshGarmin();
        ended(e.report ?? null);
      }
    }),
  ];
  return () => unlisten.forEach((p) => p.then((f) => f()).catch(() => {}));
}
