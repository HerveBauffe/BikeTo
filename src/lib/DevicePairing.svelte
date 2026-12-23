<script lang="ts">
  // Pairing in Settings › Devices: a smart trainer, a heart-rate strap and the Zwift Ride. Not paired:
  // Pair scans for that kind and lists what it finds. Paired: the name, the connection state, Forget
  // (and Reconnect while it is down) and, once connected, the battery. Paired devices are remembered
  // on this device and reconnect at launch (`startDeviceListeners`).
  import * as dev from "./devices";
  import type { Found, Kind } from "./devices";
  import { devices, disconnectDevice, type Link } from "./stores/devices.svelte";
  import RowGroup from "./RowGroup.svelte";

  const KINDS: { kind: Kind; title: string; icon: "trainer" | "heart" | "controller"; what: string; sim: Found | null }[] = [
    { kind: "trainer", title: "Smart trainer", icon: "trainer", what: "Controls the resistance for ERG workouts.", sim: dev.SIM_TRAINER },
    { kind: "heartRate", title: "Heart rate", icon: "heart", what: "A chest or arm strap. Preferred over the trainer's own reading.", sim: dev.SIM_HR },
    { kind: "controller", title: "Zwift Ride", icon: "controller", what: "Controls the ride screen: pause, skip, harder, easier.", sim: null },
  ];

  const link = (k: Kind): Link => devices[k];

  let known = $state(dev.remembered());
  // A (re)connect remembers the device and a forget removes it: follow both.
  $effect(() => {
    void [devices.trainer.state, devices.trainer.name, devices.controller.state, devices.controller.name, devices.heartRate.state, devices.heartRate.name];
    known = dev.remembered();
  });
  const knownOf = (k: Kind) => known.find((r) => r.kind === k);

  let scanning = $state<Kind | null>(null);
  let busy = $state<string | null>(null);
  let found = $state<{ kind: Kind; list: Found[] } | null>(null);
  let error = $state<{ kind: Kind; text: string } | null>(null);

  async function run<T>(kind: Kind, label: string, f: () => Promise<T>): Promise<T | undefined> {
    busy = kind;
    error = null;
    try {
      return await f();
    } catch (e) {
      error = { kind, text: `${label}: ${e}` };
    } finally {
      busy = null;
    }
  }

  async function pair(kind: Kind) {
    scanning = kind;
    found = null;
    error = null;
    try {
      const all = await dev.scan(6);
      found = { kind, list: all.filter((d) => d.kind === kind) };
    } catch (e) {
      error = { kind, text: `Scan: ${e}` };
    } finally {
      scanning = null;
    }
  }

  async function connect(d: Found) {
    await run(d.kind, "Connect", () => dev.connect(d));
    if (!error) found = null;
    known = dev.remembered();
  }

  async function forget(kind: Kind) {
    await run(kind, "Forget", () => disconnectDevice(kind));
    known = dev.remembered();
  }

  const reconnect = (kind: Kind) => run(kind, "Reconnect", async () => {
    const r = knownOf(kind);
    if (r) await dev.restore([r]);
  });

  function stateText(l: Link): string {
    if (l.state === "connected") return "Connected";
    if (l.state === "connecting") return "Connecting…";
    if (l.state === "reconnecting") return "Reconnecting…";
    return "Not connected";
  }
</script>

{#each KINDS as k (k.kind)}
  {@const l = link(k.kind)}
  {@const r = knownOf(k.kind)}
  {@const paired = l.state !== "disconnected" || !!r}
  <RowGroup icon={k.icon}>
    <div class="dev">
      <div class="text">
        <span class="title">{k.title}</span>
        {#if paired}
          <small class="muted">
            <span class="dot" class:on={l.connected} class:pending={l.state === "connecting" || l.state === "reconnecting"}></span>
            {l.name || r?.name || r?.address}, {stateText(l)}{l.denied ? ", control refused, trying anyway" : ""}
          </small>
        {:else}
          <small class="muted">{k.what}</small>
        {/if}
      </div>
      <div class="acts">
        {#if k.kind === "controller" && l.connected && devices.battery !== null}
          <span class="battery" class:low={devices.battery <= 20}>Battery {devices.battery} %</span>
        {/if}
        {#if paired}
          {#if l.state === "disconnected"}<button disabled={busy === k.kind} onclick={() => reconnect(k.kind)}>Reconnect</button>{/if}
          <button disabled={busy === k.kind} onclick={() => forget(k.kind)}>Forget</button>
        {:else}
          {#if k.sim}<button disabled={busy !== null} onclick={() => connect(k.sim!)} title="A simulated device, for trying the app without hardware">Simulate</button>{/if}
          <button class="primary" disabled={scanning !== null || busy !== null} onclick={() => pair(k.kind)}>
            {scanning === k.kind ? "Scanning…" : "Pair"}
          </button>
        {/if}
      </div>
    </div>
    {#if error?.kind === k.kind}<p class="err" role="alert">{error.text}</p>{/if}
    {#if found?.kind === k.kind}
      {#if found.list.length}
        <ul class="found" aria-label="Found {k.title.toLowerCase()} devices">
          {#each found.list as d (d.address)}
            <li>
              <span class="fname">{d.name}</span>
              <span class="muted">{d.rssi != null ? `${d.rssi} dBm` : ""}</span>
              <button disabled={busy !== null} onclick={() => connect(d)}>Connect</button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="muted none">Nothing found. Wake the device up (turn the pedals, put the strap on) and press Pair again.</p>
      {/if}
    {/if}
  </RowGroup>
{/each}
<p class="hint muted">Remembered devices reconnect at launch. They are kept on this device only.</p>

<style>
  .dev { display: flex; align-items: center; justify-content: space-between; gap: 1rem; min-height: 3.4rem; flex-wrap: wrap; }
  .text { display: flex; flex-direction: column; gap: 0.15rem; min-width: 0; flex: 1 1 14rem; }
  .title { font-size: 1.05rem; font-weight: 600; }
  small { font-size: 0.82rem; line-height: 1.35; }
  .acts { display: flex; align-items: center; gap: 0.5rem; flex: none; }
  .dot { vertical-align: 0.05em; margin-right: 0.15rem; }
  .dot.pending { background: var(--warn); }
  .battery { font-size: 0.85rem; color: var(--muted); background: var(--high); padding: 0.2rem 0.65rem; border-radius: 999px; }
  .battery.low { color: var(--warn); }
  .found { list-style: none; margin: 0.4rem 0 0.2rem; padding: 0; display: grid; gap: 0.35rem; }
  .found li { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 0.75rem; align-items: center; background: var(--high); padding: 0.4rem 0.4rem 0.4rem 0.9rem; border-radius: 12px; }
  .fname { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .none, .err { margin: 0.3rem 0 0.1rem; font-size: 0.85rem; }
  .err { color: var(--bad); }
  .hint { font-size: 0.8rem; margin: 0.2rem 0.25rem 0.4rem; }
</style>
