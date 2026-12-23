// Typed wrappers around the Rust device commands and events (src-tauri/src/devices.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Kind = "trainer" | "controller" | "heartRate";
export type Button =
  | "shiftUp" | "shiftDown" | "up" | "down" | "left" | "right"
  | "a" | "b" | "y" | "z" | "powerUp" | "onOff";

export interface Found { address: string; name: string; kind: Kind; rssi: number | null }
export interface BikeData {
  speedKmh: number | null;
  cadenceRpm: number | null;
  powerW: number | null;
  hrBpm: number | null;
}
export type LinkState = "connected" | "connecting" | "reconnecting" | "disconnected";
export interface Status {
  kind: Kind;
  connected: boolean;
  name: string;
  denied: boolean;
  /** `connecting` at first connect or launch, `reconnecting` after a drop (retried with backoff). */
  state: LinkState;
  /** Empty after an explicit disconnect. */
  address: string;
  simulated: boolean;
}
/** `hr:data`: a heart rate measurement; `rr` holds RR intervals in ms when the strap sends them. */
export interface HeartRateData { bpm: number; rr?: number[] }
export interface Remembered { kind: Kind; address: string; name: string }

/** Simulated devices (Rust-side, same events as real ones): pass these to the connect commands. */
export const SIM_TRAINER: Found = { address: "sim:trainer", name: "Simulated trainer", kind: "trainer", rssi: null };
export const SIM_HR: Found = { address: "sim:hr", name: "Simulated HR", kind: "heartRate", rssi: null };
/** The trainer's answer to a control point command (`Reply` in velo-ble/src/ftms.rs). */
export type Reply = "success" | "denied" | "silent" | { failed: number };

export const replyText = (r: Reply) => (typeof r === "string" ? r : `failed (0x${r.failed.toString(16)})`);

export const scan = (seconds = 5) => invoke<Found[]>("ble_scan", { seconds });
export const connectTrainer = (d: Found) =>
  invoke<boolean>("trainer_connect", { address: d.address, name: d.name });
export const connectController = (d: Found) =>
  invoke<void>("controller_connect", { address: d.address, name: d.name });
export const connectHr = (d: Found) => invoke<void>("hr_connect", { address: d.address, name: d.name });
/** Connect `d` with the command for its kind. */
export const connect = (d: Found): Promise<unknown> =>
  d.kind === "trainer" ? connectTrainer(d) : d.kind === "controller" ? connectController(d) : connectHr(d);
/** Reconnect remembered devices (at launch); retried in the background until connected. */
export const restore = (remembered: Remembered[]) => invoke<void>("devices_restore", { remembered });
/** Disconnect one kind and stop reconnecting it. */
export const disconnect = (kind: Kind) => invoke<void>("device_disconnect", { kind });

export const onTrainerData = (f: (d: BikeData) => void): Promise<UnlistenFn> =>
  listen<BikeData>("trainer:data", (e) => f(e.payload));
export const onHeartRate = (f: (d: HeartRateData) => void): Promise<UnlistenFn> =>
  listen<HeartRateData>("hr:data", (e) => f(e.payload));
export const onButton = (f: (b: Button) => void): Promise<UnlistenFn> =>
  listen<{ button: Button }>("controller:button", (e) => f(e.payload.button));
export const onBattery = (f: (percent: number) => void): Promise<UnlistenFn> =>
  listen<{ percent: number }>("controller:battery", (e) => f(e.payload.percent));
export const onControlReply = (f: (op: string, reply: Reply) => void): Promise<UnlistenFn> =>
  listen<{ op: string; reply: Reply }>("trainer:control", (e) => f(e.payload.op, e.payload.reply));
export const onMachineStatus = (f: (text: string) => void): Promise<UnlistenFn> =>
  listen<{ text: string }>("trainer:status", (e) => f(e.payload.text));
export const onStatus = (f: (s: Status) => void): Promise<UnlistenFn> =>
  listen<Status>("device:status", (e) => f(e.payload));

// Last connected device per kind, so the app reconnects at launch (localStorage until storage lands).
const REMEMBER_KEY = "biketo.devices";
type Store = Pick<Storage, "getItem" | "setItem">;
const KINDS: Kind[] = ["trainer", "controller", "heartRate"];

export function remembered(store: Store = localStorage): Remembered[] {
  try {
    const saved = JSON.parse(store.getItem(REMEMBER_KEY) ?? "{}") as Partial<Record<Kind, { address?: unknown; name?: unknown }>>;
    return KINDS.flatMap((kind) => {
      const r = saved?.[kind];
      return r && typeof r.address === "string" && r.address && typeof r.name === "string"
        ? [{ kind, address: r.address, name: r.name }]
        : [];
    });
  } catch {
    return [];
  }
}

/** Remember `address` for `kind`, or forget the kind with `null`. */
export function remember(kind: Kind, device: { address: string; name: string } | null, store: Store = localStorage) {
  const all = Object.fromEntries(remembered(store).map((r) => [r.kind, { address: r.address, name: r.name }]));
  if (device) all[kind] = { address: device.address, name: device.name };
  else delete all[kind];
  store.setItem(REMEMBER_KEY, JSON.stringify(all));
}
