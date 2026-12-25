// Saved activities (history), the one being viewed, and unfinished rides to recover.
import * as api from "../activities";
import type { Activity, PendingRide } from "../activities";
import { NO_FILTER, type HistoryBy, type HistoryFilter } from "../historyView";
import { go, router, within } from "./router.svelte";
import { session } from "./session.svelte";
import { syncAfterRecovery } from "./sync.svelte";

export const history = $state({
  list: [] as Activity[],
  loaded: false,
  /** The activity shown on the "activity" screen. */
  current: null as Activity | null,
  pending: [] as PendingRide[],
  error: null as string | null,
  /** The list: grouped by week or month, filtered (kept while an activity is open). */
  by: "week" as HistoryBy,
  filter: { ...NO_FILTER } as HistoryFilter,
  /** How many groups the list shows; "Show more" adds to it. */
  shown: 12,
  /** Groups the rider opened or closed, by key (untouched: the newest is open). */
  open: {} as Record<string, boolean>,
  /** Page scroll when an activity was opened from the Calendar's History list; the Calendar restores it on return. */
  returnScroll: null as number | null,
});

export async function refreshHistory() {
  try {
    history.list = await api.list();
    history.error = null;
  } catch (e) {
    history.error = String(e);
  }
  history.loaded = true;
}

/** The rides under the one shown, when a ride was opened from a ride. */
let under: Activity[] = [];
within.back = () => {
  const a = under.pop();
  if (a) history.current = a;
  return !!a;
};

export function openActivity(a: Activity) {
  if (router.screen === "activity" && history.current && history.current.id !== a.id) {
    under.push(history.current);
    router.stack.push("activity");
    scrollTo(0, 0);
  } else if (!router.stack.includes("activity")) under = [];
  history.current = a;
  go("activity");
}

/** Open an activity known by its id; an error when it is gone. */
export async function openActivityId(id: string) {
  openActivity(history.list.find((x) => x.id === id) ?? (await api.get(id)));
}

/** Replace an activity everywhere it is shown. */
export function replaceActivity(a: Activity) {
  history.list = history.list.map((x) => (x.id === a.id ? a : x));
  under = under.map((x) => (x.id === a.id ? a : x));
  if (history.current?.id === a.id) history.current = a;
  if (session.recorded?.activity?.id === a.id) session.recorded = { ...session.recorded, activity: a };
}

export async function rate(id: string, rpe: number | null): Promise<Activity> {
  const a = await api.setRpe(id, rpe);
  replaceActivity(a);
  return a;
}

export async function removeActivity(id: string) {
  await api.remove(id);
  history.list = history.list.filter((x) => x.id !== id);
  under = under.filter((x) => x.id !== id);
  if (history.current?.id === id) history.current = null;
}

/** Set the bike of rides (D-38), then reload what is shown. Resolves to the number changed. */
export async function assignBike(ids: string[], bikeId: string | null): Promise<number> {
  const n = await api.activitySetBike(ids, bikeId);
  await reloadAfterBulk(ids);
  return n;
}

/** Change the ride type of cycling rides, then reload what is shown. */
export async function assignSport(ids: string[], sport: api.Sport): Promise<number> {
  const n = await api.activitySetSport(ids, sport);
  await reloadAfterBulk(ids);
  return n;
}

async function reloadAfterBulk(ids: string[]) {
  const cur = history.current;
  if (cur && ids.includes(cur.id)) replaceActivity(await api.get(cur.id));
  if (history.loaded) await refreshHistory();
}

export const exportFit = (id: string) => api.exportFit(id);
export const fitPath = (id: string) => api.fitPath(id);

export async function refreshPending() {
  try {
    history.pending = await api.pendingRides();
  } catch (e) {
    history.pending = [];
    history.error = String(e);
  }
}

/** Save an unfinished ride; returns the activity, or the reason nothing was saved. */
export async function recoverRide(rideId: string): Promise<api.Recorded> {
  const r = await api.recoverRide(rideId);
  history.pending = history.pending.filter((p) => p.rideId !== rideId);
  if (r.activity) {
    history.list = [r.activity, ...history.list];
    syncAfterRecovery(); // the ride is over: send it to WebDAV and Garmin (D-42, D-45)
  }
  return r;
}

export async function discardRide(rideId: string) {
  await api.discardRide(rideId);
  history.pending = history.pending.filter((p) => p.rideId !== rideId);
}
