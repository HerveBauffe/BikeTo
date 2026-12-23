// What the page and the phone's own shell (MainActivity.kt) tell each other. On a computer the
// phone is not there and nothing happens.
import { closeTop } from "./escape";
import { back, router } from "./stores/router.svelte";

interface Phone { ready(): void }
const phone = () => (globalThis as { BikeToPhone?: Phone }).BikeToPhone;

/** The first screen has its content: the splash can go. */
export const shellReady = () => phone()?.ready();

/** The phone's back gesture. False: nothing to close or go back to, so the app leaves. */
export function goBack(): boolean {
  if (closeTop()) return true;
  // A swipe by mistake must not leave a ride; its menu does.
  if (router.screen === "ride") return true;
  return back();
}

export function installBack() {
  (window as { biketoBack?: () => boolean }).biketoBack = goBack;
}
