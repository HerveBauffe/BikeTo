// Device connection state shared by the shell header, Devices and Ride screens.
// Listeners are installed once by App (`startDeviceListeners`).
import * as dev from "../devices";
import type { BikeData, Button, Found, Kind, LinkState } from "../devices";

export interface Link {
  name: string;
  connected: boolean;
  since: number | null;
  drops: number;
  denied: boolean;
  state: LinkState;
  simulated: boolean;
}
const emptyLink = (): Link => ({
  name: "", connected: false, since: null, drops: 0, denied: false, state: "disconnected", simulated: false,
});

/** Strap readings older than this are ignored (same rule as the ride engine). */
const HR_STALE_MS = 3000;

export const devices = $state({
  found: [] as Found[],
  trainer: emptyLink(),
  controller: emptyLink(),
  heartRate: emptyLink(),
  /** Latest strap (or simulated strap) reading. */
  hr: null as { bpm: number; at: number } | null,
  data: { speedKmh: null, cadenceRpm: null, powerW: null, hrBpm: null } as BikeData,
  /** Last 3 s of power readings, for a smoothed display. */
  recentPower: [] as { at: number; w: number }[],
  battery: null as number | null,
  /** The controller button pressed last (Settings › Controller finds it). */
  pressed: null as { button: Button; at: number } | null,
  trainerLog: [] as { at: string; text: string }[],
});

const time = () => new Date().toLocaleTimeString();

export function logTrainer(text: string) {
  devices.trainerLog = [{ at: time(), text }, ...devices.trainerLog].slice(0, 14);
}

/** 3 s average power, or the last reading. */
export function smoothedPower(now = Date.now()): number | null {
  const recent = devices.recentPower.filter((p) => now - p.at <= 3000);
  if (!recent.length) return devices.data.powerW;
  return recent.reduce((a, p) => a + p.w, 0) / recent.length;
}

/** Heart rate: the strap while its readings are fresh, else what the trainer relays. */
export function currentHr(now = Date.now()): number | null {
  if (devices.hr && now - devices.hr.at <= HR_STALE_MS) return devices.hr.bpm;
  return devices.data.hrBpm;
}

const links: Record<Kind, Link> = {
  get trainer() { return devices.trainer; },
  get controller() { return devices.controller; },
  get heartRate() { return devices.heartRate; },
};

/** Disconnect one device kind and forget it, so it isn't reconnected at launch. */
export async function disconnectDevice(kind: Kind) {
  dev.remember(kind, null);
  await dev.disconnect(kind);
}

export function startDeviceListeners(onButton: (b: Button) => void): () => void {
  const unlisten = [
    dev.onTrainerData((d) => {
      devices.data = d;
      if (d.powerW != null) {
        const now = Date.now();
        devices.recentPower = [...devices.recentPower.filter((p) => now - p.at <= 3000), { at: now, w: d.powerW }];
      }
    }),
    dev.onHeartRate((d) => (devices.hr = { bpm: d.bpm, at: Date.now() })),
    dev.onButton((b) => {
      devices.pressed = { button: b, at: Date.now() };
      onButton(b);
    }),
    dev.onBattery((p) => (devices.battery = p)),
    dev.onControlReply((op, reply) => logTrainer(`control ${op} answered ${dev.replyText(reply)}`)),
    dev.onMachineStatus((text) => logTrainer(`trainer: ${text}`)),
    dev.onStatus((s) => {
      const link = links[s.kind];
      if (!link) return;
      // an explicit disconnect is not a drop
      if (link.connected && !s.connected && s.state !== "disconnected") link.drops += 1;
      // uptime of the current connection: restarts on every (re)connect
      link.since = s.connected ? (link.connected ? link.since : Date.now()) : null;
      link.connected = s.connected;
      link.name = s.name;
      link.denied = s.denied;
      link.state = s.state ?? (s.connected ? "connected" : "disconnected");
      link.simulated = s.simulated ?? false;
      if (s.connected && s.address) dev.remember(s.kind, { address: s.address, name: s.name });
      if (s.kind === "heartRate" && !s.connected) devices.hr = null;
    }),
  ];
  // reconnect the remembered devices once the listeners are in place to see their status
  Promise.all(unlisten)
    .then(() => {
      const saved = dev.remembered();
      if (saved.length) return dev.restore(saved);
    })
    .catch((e) => console.warn("device restore failed", e));
  return () => unlisten.forEach((p) => p.then((f) => f()).catch(() => {}));
}
