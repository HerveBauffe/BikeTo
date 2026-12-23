// Bikes, components and maintenance (D-38): the gear overview (one command returns everything,
// computed on the fly in Rust) and the bike / component being viewed.
import * as api from "../wear";
import type { GearOverview } from "../wear";
import { go } from "./router.svelte";

export const gear = $state({
  overview: null as GearOverview | null,
  loaded: false,
  error: null as string | null,
  /** The bike chosen on the Gear screen; null = the first one with something due. */
  shownId: null as string | null,
  /** The bike shown on the "bike" screen; null = a new bike. */
  bikeId: null as string | null,
  /** The component shown on the "component" screen. */
  componentId: null as string | null,
});

/** Reload the overview. `quiet`: keep errors out of the UI (Gear badge, Today). */
export async function refreshGear(quiet = false): Promise<GearOverview | null> {
  try {
    gear.overview = await api.gearOverview();
    gear.error = null;
  } catch (e) {
    if (!quiet) gear.error = String(e);
  }
  gear.loaded = true;
  return gear.overview;
}

export function openBike(id: string | null) {
  gear.bikeId = id;
  go("bike");
}

export function openComponent(id: string) {
  gear.componentId = id;
  go("component");
}

export const bikeName = (id: string | null | undefined) =>
  (id && gear.overview?.bikes.find((b) => b.id === id)?.name) || null;
