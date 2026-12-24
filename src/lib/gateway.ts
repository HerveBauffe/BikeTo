// The gateway (D-67, `gateway.rs`): the controller's buttons go to another training app over the
// network. Typed wrappers and the button table; Rust sends what the table says.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Button } from "./devices";
import { BUTTONS } from "./settings";

/** `velo_ble::obc::AppAction`. */
export type AppAction =
  | "shiftUp" | "shiftDown" | "up" | "down" | "left" | "right" | "select" | "back" | "menu" | "home" | "steerLeft" | "steerRight"
  | "harder" | "easier" | "skipInterval" | "previousInterval" | "pause" | "resume" | "lap" | "uTurn" | "changeMode" | "camera" | "hud" | "map";
export type AppTable = Partial<Record<Button, AppAction>>;

/** A connected app; an empty id = it didn't say, no actions = it didn't say which it uses. */
export interface ConnectedApp { id: string; version: string; actions: AppAction[] }
export interface GatewayStatus { on: boolean; name: string; apps: ConnectedApp[] }

export const gatewayStatus = () => invoke<GatewayStatus>("gateway_status");
export const gatewayStart = (table: AppTable) => invoke<GatewayStatus>("gateway_start", { table });
export const gatewayStop = () => invoke<void>("gateway_stop");
export const gatewayButtons = (table: AppTable) => invoke<void>("gateway_buttons", { table });
export const onGatewayStatus = (f: (s: GatewayStatus) => void) => listen<GatewayStatus>("gateway:status", (e) => f(e.payload));

/** Actions offered per button. */
export const APP_ACTIONS: { action: AppAction | null; label: string }[] = [
  { action: "shiftUp", label: "Shift up" },
  { action: "shiftDown", label: "Shift down" },
  { action: "up", label: "Up" },
  { action: "down", label: "Down" },
  { action: "left", label: "Left" },
  { action: "right", label: "Right" },
  { action: "select", label: "Select" },
  { action: "back", label: "Back" },
  { action: "menu", label: "Menu" },
  { action: "home", label: "Home" },
  { action: "pause", label: "Pause" },
  { action: "resume", label: "Resume" },
  { action: "harder", label: "Harder" },
  { action: "easier", label: "Easier" },
  { action: "skipInterval", label: "Next interval" },
  { action: "previousInterval", label: "Previous interval" },
  { action: "lap", label: "Lap" },
  { action: "changeMode", label: "Change mode (ERG or not)" },
  { action: "steerLeft", label: "Steer left" },
  { action: "steerRight", label: "Steer right" },
  { action: "uTurn", label: "U-turn" },
  { action: "camera", label: "Change camera" },
  { action: "hud", label: "Show or hide the display" },
  { action: "map", label: "Show or hide the map" },
  { action: null, label: "Nothing" },
];

export const DEFAULT_APP_TABLE: AppTable = {
  shiftUp: "shiftUp", shiftDown: "shiftDown", up: "up", down: "down", left: "left", right: "right",
  a: "select", b: "back", y: "menu", z: "pause", powerUp: "harder", onOff: "easier",
};

export const isDefaultAppTable = (t: AppTable) => BUTTONS.every((b) => t[b.button] === DEFAULT_APP_TABLE[b.button]);

/** The table to use from the stored one (`settings/controls`, `app`); unknown entries are dropped. */
export function resolveAppTable(stored: Record<string, string> | undefined): AppTable {
  if (!stored || typeof stored !== "object") return { ...DEFAULT_APP_TABLE };
  const table: AppTable = {};
  for (const { button } of BUTTONS) {
    const a = APP_ACTIONS.find((x) => x.action === stored[button])?.action;
    if (a) table[button] = a;
  }
  return table;
}

/** The offered actions, those a connected app doesn't use marked. */
export function appActions(apps: ConnectedApp[]): { action: AppAction | null; label: string; note?: string }[] {
  const said = apps.filter((a) => a.actions.length);
  if (!said.length || said.length < apps.length) return APP_ACTIONS;
  return APP_ACTIONS.map((x) => (x.action && !said.some((a) => a.actions.includes(x.action!)) ? { ...x, note: "The connected app doesn't use it" } : x));
}

/** Who is connected, for the status line. */
export const appNames = (apps: ConnectedApp[]): string => [...new Set(apps.map((a) => a.id || "an app"))].join(", ");
