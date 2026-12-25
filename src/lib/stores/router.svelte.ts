// Store-based router: a screen name and a back stack.
export type Screen =
  /** "home" is Today. */
  | "home" | "library" | "settings" | "ride" | "summary" | "activity"
  | "workout" | "editor" | "dashboard" | "calendar" | "plan" | "planGrid" | "week" | "strength"
  | "gear" | "bike" | "component" | "block";

/** `anchor`: a section the next screen should open at (e.g. Settings → "goals"); the screen clears it. */
export const router = $state<{ screen: Screen; stack: Screen[]; anchor: string | null }>({ screen: "home", stack: [], anchor: null });

/**
 * Leave guard (the editor's unsaved changes): called before `go`/`back` leave the screen.
 * Return true to block; call `proceed` later to leave anyway (the guard is removed first).
 */
type Guard = (proceed: () => void) => boolean;
let guard: Guard | null = null;

/** Install a leave guard; returns its remover. */
export function setLeaveGuard(g: Guard): () => void {
  guard = g;
  return () => {
    if (guard === g) guard = null;
  };
}

function blocked(proceed: () => void): boolean {
  const g = guard;
  if (!g) return false;
  return g(() => {
    if (guard === g) guard = null;
    proceed();
  });
}

/** Go to a screen. `replace` drops the current one from history (ride → summary → home). */
/** Every page opens at its top; one that remembers its place scrolls there itself. */
const top = () => globalThis.scrollTo?.(0, 0);

export function go(screen: Screen, replace = false, anchor: string | null = null) {
  if (screen === router.screen) return;
  if (blocked(() => go(screen, replace, anchor))) return;
  if (!replace) router.stack.push(router.screen);
  router.anchor = anchor;
  router.screen = screen;
  top();
}

/**
 * Set by a screen that opens another of its own kind (a ride from a ride, which puts its screen on
 * the stack twice): shows the one before, or false when there is none left.
 */
export const within: { back: (() => boolean) | null } = { back: null };

/** Previous screen, or false when there is none. */
export function back(): boolean {
  if (!router.stack.length) return false;
  if (blocked(() => back())) return true;
  const prev = router.stack.pop();
  if (!prev) return false;
  if (prev === router.screen && !within.back?.()) return back();
  // Strength opens from Settings › Training: back to that section.
  router.anchor = prev === "settings" && router.screen === "strength" ? "training" : null;
  router.screen = prev;
  top();
  return true;
}

/**
 * Go back to `screen` (a fixed "‹ Screen" link): pop the stack down to its last entry, or open it
 * as the only screen below the current tab when it isn't in the history.
 */
export function backTo(screen: Screen) {
  if (screen === router.screen) return;
  if (blocked(() => backTo(screen))) return;
  const i = router.stack.lastIndexOf(screen);
  router.stack.length = i >= 0 ? i : 0;
  router.anchor = null;
  router.screen = screen;
  top();
}

/** Reset the history to a single screen. */
export function reset(screen: Screen) {
  router.stack.length = 0;
  router.anchor = null;
  router.screen = screen;
  top();
}
