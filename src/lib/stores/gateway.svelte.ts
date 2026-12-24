// The gateway's state (D-67). The listener is installed once by App.
import * as api from "../gateway";
import type { AppTable, GatewayStatus } from "../gateway";
import { settings } from "./settings.svelte";

export const gateway = $state({ on: false, name: "", apps: [] as GatewayStatus["apps"], busy: false, error: "" });

const apply = (s: GatewayStatus) => void Object.assign(gateway, s);

export async function setGateway(on: boolean) {
  if (gateway.busy) return;
  gateway.busy = true;
  gateway.error = "";
  try {
    if (on) apply(await api.gatewayStart(settings.appButtons as AppTable));
    else await api.gatewayStop();
  } catch (e) {
    gateway.error = String(e);
  } finally {
    gateway.busy = false;
  }
}

export function startGatewayListener(): () => void {
  const off = api.onGatewayStatus(apply);
  off.then(api.gatewayStatus).then(apply).catch(() => {});
  return () => void off.then((f) => f()).catch(() => {});
}
