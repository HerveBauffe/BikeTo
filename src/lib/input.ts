// The input Action bus, used by the Ride screen only (D-36).
//
// The Zwift Ride controller works during a ride (workout or free ride, including the ride menu)
// and nowhere else: buttons received while no layer is pushed are ignored, and outside the ride
// the keyboard behaves like a normal web page. On the ride, keyboard and controller buttons
// become `Action`s through the binding tables below; Settings remaps the button table
// (`setBindings`). The Ride screen pushes one layer; its menu uses fixed, non-remappable inputs
// through the layer's `button` / `key` hooks.
import type { Button } from "./devices";
import type { Command } from "./ride";

export type Action =
  | "menu" | "playPause" | "skipForward" | "skipBack" | "seekForward" | "seekBack"
  | "intensityUp" | "intensityDown" | "shiftUp" | "shiftDown";

export type Source = "keyboard" | "controller" | "touch";

/** Zwift Ride buttons → ride actions. Unlisted buttons do nothing. */
export const DEFAULT_BUTTON_BINDINGS: Partial<Record<Button, Action>> = {
  a: "playPause",
  b: "menu",
  left: "skipBack",
  right: "skipForward",
  up: "intensityUp",
  down: "intensityDown",
  shiftUp: "shiftUp",
  shiftDown: "shiftDown",
  y: "seekForward",
  z: "seekBack",
};

/** Keyboard (`KeyboardEvent.key`) → ride actions. The keyboard stands in for the controller. */
export const DEFAULT_KEY_BINDINGS: Record<string, Action> = {
  " ": "playPause", Enter: "playPause",
  ArrowLeft: "skipBack", ArrowRight: "skipForward",
  ArrowUp: "intensityUp", ArrowDown: "intensityDown",
  "+": "shiftUp", "=": "shiftUp", "-": "shiftDown",
  PageUp: "seekForward", PageDown: "seekBack",
  Escape: "menu", Backspace: "menu",
};

/** Default big intensity step for the D-pad (the shift buttons give ±1 % in ERG, via the
 *  engine). Settings can change it: see `setIntensityStep` / `intensityStep`. */
export const INTENSITY_BIG_STEP = 5;
export const SEEK_STEP_S = 60;

/** Ride-context actions → engine commands. `menu` is handled by the ride page itself. */
export const RIDE_COMMANDS: Partial<Record<Action, Command>> = {
  playPause: "togglePause",
  skipForward: "skipForward",
  skipBack: "skipBack",
  seekForward: { seekBy: SEEK_STEP_S },
  seekBack: { seekBy: -SEEK_STEP_S },
  intensityUp: { adjustIntensity: INTENSITY_BIG_STEP },
  intensityDown: { adjustIntensity: -INTENSITY_BIG_STEP },
  shiftUp: "shiftUp",
  shiftDown: "shiftDown",
};

let bigStep = INTENSITY_BIG_STEP;

/** Current D-pad intensity step, in %. */
export const intensityStep = () => bigStep;

/** Set the D-pad intensity step (Settings › Ride), 1–10 %. Updates `RIDE_COMMANDS`. */
export function setIntensityStep(pct: number = INTENSITY_BIG_STEP) {
  bigStep = Number.isFinite(pct) ? Math.min(10, Math.max(1, Math.round(pct))) : INTENSITY_BIG_STEP;
  RIDE_COMMANDS.intensityUp = { adjustIntensity: bigStep };
  RIDE_COMMANDS.intensityDown = { adjustIntensity: -bigStep };
}

let buttonBindings = DEFAULT_BUTTON_BINDINGS;
let keyBindings = DEFAULT_KEY_BINDINGS;

/** Replace the binding tables (Settings › Controller buttons during a ride, see `settings.ts`). */
export function setBindings(
  buttons: Partial<Record<Button, Action>> = DEFAULT_BUTTON_BINDINGS,
  keys: Record<string, Action> = DEFAULT_KEY_BINDINGS,
) {
  buttonBindings = buttons;
  keyBindings = keys;
}

export const buttonAction = (b: Button): Action | null => buttonBindings[b] ?? null;
export const keyAction = (key: string): Action | null => keyBindings[key] ?? null;

export interface Layer {
  /** Return true when the action was consumed; otherwise it falls to the layer below. */
  handle: (a: Action, source: Source) => boolean;
  /** Fixed (non-remappable) hooks that see raw input first, e.g. for the ride menu. Return true to consume. */
  button?: (b: Button) => boolean;
  key?: (e: KeyboardEvent) => boolean;
}

const layers: Layer[] = [];

/** Push a layer on top; returns its remover (use as an effect / onMount cleanup). */
export function pushLayer(layer: Layer): () => void {
  layers.push(layer);
  return () => {
    const i = layers.lastIndexOf(layer);
    if (i >= 0) layers.splice(i, 1);
  };
}

/** Send an action down the layer stack, top first. Returns whether a layer consumed it. */
export function dispatch(a: Action, source: Source = "touch"): boolean {
  for (let i = layers.length - 1; i >= 0; i--) if (layers[i].handle(a, source)) return true;
  return false;
}

/** A controller button. Ignored (false) while no layer is active, i.e. outside the ride. */
export function dispatchButton(b: Button): boolean {
  const top = layers.at(-1);
  if (!top) return false;
  if (top.button?.(b)) return true;
  const a = buttonAction(b);
  return a ? dispatch(a, "controller") : false;
}

/** Keyboard entry point. Does nothing outside the ride (no layer), so the page behaves normally. */
export function dispatchKey(e: KeyboardEvent): boolean {
  const top = layers.at(-1);
  if (!top || e.ctrlKey || e.altKey || e.metaKey) return false;
  if (top.key?.(e)) {
    e.preventDefault();
    return true;
  }
  const a = keyAction(e.key);
  if (!a) return false;
  if (dispatch(a, "keyboard")) {
    e.preventDefault();
    return true;
  }
  return false;
}

/** Test helper. */
export function _resetLayers() {
  layers.length = 0;
  setBindings();
  setIntensityStep();
}
