// WebDAV sync (D-45): the status, the progress of a long run,
// and every frontend sync trigger. Each trigger runs `sync_all` (WebDAV, then Garmin per mode):
// - app start: Garmin if due (> 1 h);
// - back to the foreground: WebDAV only, when configured and the last sync is > 60 s old or was cut short;
// - a sync cut short while the app is on screen: again a few seconds later, twice at most;
// - after a saved ride or a recovery save: Garmin always.
// Never during a ride. The 30 s debounce after local changes runs in Rust.
// Listeners are installed once by App (`startSyncListeners`).
import * as api from "../sync";
import type { GarminMode, SyncAllResult, SyncProgress, SyncReport, SyncStatus } from "../sync";
import { onRecorded } from "../activities";
import { garmin, garminRuns, notifySynced, refreshGarmin, riding } from "./garmin.svelte";
import { initSettings, settings } from "./settings.svelte";
import { library, refreshLibrary } from "./library.svelte";
import { refreshGear } from "./gear.svelte";

export const sync = $state({
  status: null as SyncStatus | null,
  /** A WebDAV run is going on (from `sync:webdav`, or our own call). */
  syncing: false,
  /** Progress of a long run (first sync), null otherwise. */
  progress: null as SyncProgress | null,
});

export async function refreshSync(): Promise<SyncStatus | null> {
  try {
    const s = await api.syncStatus();
    sync.status = s;
    sync.syncing = s.syncing;
    return s;
  } catch {
    return sync.status; // no backend (plain browser)
  }
}

/** Store a status returned by a command (configure, disconnect, rename). */
export function setSyncStatus(s: SyncStatus) {
  sync.status = s;
  sync.syncing = s.syncing;
}

/**
 * Run `sync_all`. `quiet`: background triggers, errors only land in the stored statuses.
 * `rideOver`: the finished ride may still be loaded (after a save). Resolves to the result, or
 * null when skipped or refused.
 */
export async function syncAll(
  mode: GarminMode, opts: { quiet?: boolean; rideOver?: boolean } = {},
): Promise<SyncAllResult | null> {
  const { quiet = true, rideOver = false } = opts;
  if (!rideOver && riding()) return null;
  const webdav = !!sync.status?.configured;
  if (!webdav && !garmin.status?.connected) return null;
  if (webdav) sync.syncing = true;
  if (mode === "always" && garminRuns()) garmin.syncing = true;
  try {
    const r = await api.syncAll(mode);
    if (r.garmin?.weightKg != null) settings.weightKg = r.garmin.weightKg;
    return r;
  } catch (e) {
    if (!quiet) throw e;
    return null;
  } finally {
    await Promise.all([refreshSync(), refreshGarmin()]);
  }
}

/** A sync after a saved ride was refused (the finished ride was still loaded): retry once it is left. */
let retryWhenLeft = false;

/** Background sync after a ride was saved (the ride is over): Garmin pull links the watch recording, WebDAV pushes it. */
async function afterSave() {
  retryWhenLeft = (await syncAll("always", { rideOver: true })) == null && wouldSync();
}

const wouldSync = () => !!sync.status?.configured || garminRuns();

/** Called by App when no ride is loaded any more. */
export function rideLeft() {
  if (!retryWhenLeft) return;
  retryWhenLeft = false;
  void afterSave().then(() => (retryWhenLeft = false));
}

/** After a recovered ride was saved as an activity. */
export const syncAfterRecovery = () => void afterSave();

/** App start: load both statuses, then sync (Garmin only if its last run is older than 1 h). */
export async function startupSync() {
  await Promise.all([refreshSync(), refreshGarmin()]);
  if (!riding()) void syncAll("ifDue");
}

/** Synced records arrived: reload what the stores hold, then let the screens reload theirs. */
async function reloadData() {
  await Promise.allSettled([
    riding() ? Promise.resolve() : initSettings(),
    library.loaded ? refreshLibrary() : Promise.resolve(),
    refreshGear(true),
  ]);
  notifySynced(null);
}

/** Syncs cut short in a row, since the app came to the foreground. */
let cut = 0;
const RETRIES = 2;
const RETRY_MS = 3_000;

function retryIfCut(r: SyncReport | null | undefined) {
  if (!r?.interrupted) {
    cut = 0;
    return;
  }
  if (document.visibilityState !== "visible" || cut >= RETRIES) return;
  cut++;
  setTimeout(() => {
    if (document.visibilityState === "visible" && sync.status?.configured && !sync.syncing) void syncAll("never");
  }, RETRY_MS);
}

function onVisible() {
  if (document.visibilityState !== "visible") return;
  cut = 0;
  if (api.shouldSyncOnFocus(sync.status, riding())) void syncAll("never");
}

export function startSyncListeners(): () => void {
  const unlisten = [
    api.onSyncWebdav((e) => {
      sync.syncing = e.running;
      sync.progress = null;
      if (sync.status) sync.status = { ...sync.status, syncing: e.running };
      if (!e.running) {
        void refreshSync();
        if (api.changedData(e.report)) void reloadData();
        retryIfCut(e.report);
      }
    }),
    api.onSyncProgress((p) => (sync.progress = p)),
    onRecorded((r) => {
      if (r.activity) void afterSave();
    }),
  ];
  document.addEventListener("visibilitychange", onVisible);
  return () => {
    document.removeEventListener("visibilitychange", onVisible);
    unlisten.forEach((p) => p.then((f) => f()).catch(() => {}));
  };
}
