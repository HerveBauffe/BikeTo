<script lang="ts">
  // Settings › Controller: send the buttons to another app (D-67), and what each one does there or
  // during a ride (D-36).
  import ButtonMap from "./ButtonMap.svelte";
  import Segmented from "./Segmented.svelte";
  import Toggle from "./Toggle.svelte";
  import type { Button } from "./devices";
  import { DEFAULT_APP_TABLE, appActions, appNames, isDefaultAppTable, type AppAction } from "./gateway";
  import type { Action } from "./input";
  import { ACTIONS, defaultTable, isDefaultTable, remapProblem, withBinding } from "./settings";
  import { devices } from "./stores/devices.svelte";
  import { gateway, setGateway } from "./stores/gateway.svelte";
  import { saveAppTable, saveButtonTable, settings } from "./stores/settings.svelte";

  let { onflash }: { onflash: (text: string, bad?: boolean) => void } = $props();

  type Where = "ride" | "app";
  const WHERE: { value: Where; label: string }[] = [{ value: "ride", label: "In BikeTo" }, { value: "app", label: "In another app" }];
  let where = $state<Where>(gateway.on ? "app" : "ride");
  const isDefault = $derived(where === "ride" ? isDefaultTable(settings.buttons) : isDefaultAppTable(settings.appButtons));

  async function save(f: () => Promise<void>, done = "Saved"): Promise<string | null> {
    try {
      await f();
      onflash(done);
      return null;
    } catch (e) {
      return `Not saved: ${e instanceof Error ? e.message : e}`;
    }
  }
  async function pickRide(b: Button, a: Action | null): Promise<string | null> {
    const next = withBinding(settings.buttons, b, a);
    return remapProblem(next) ?? save(() => saveButtonTable(next));
  }
  const pickApp = (b: Button, a: AppAction | null) => save(() => saveAppTable(withBinding(settings.appButtons, b, a)));
  async function reset() {
    const problem = await save(() => (where === "ride" ? saveButtonTable(defaultTable()) : saveAppTable({ ...DEFAULT_APP_TABLE })), "Default buttons");
    if (problem) onflash(problem, true);
  }
  async function toggle(on: boolean) {
    await setGateway(on);
    if (gateway.on) where = "app";
  }

  const how = $derived(
    gateway.on
      ? "Press a button to try it in the other app. Tap one here to change what it does."
      : devices.controller.connected
        ? "Press a button on the controller, or tap it here, to change what it does."
        : "Tap a button to change what it does. With the controller connected, you can also press it.",
  );
</script>

<div>
  <Toggle label="Use the buttons in another app" hint="Shift gears in TrainingPeaks Virtual, for example" checked={gateway.on} disabled={gateway.busy} onchange={toggle} />
  {#if gateway.error}<p class="error" role="alert">{gateway.error}</p>{/if}
  {#if gateway.on}
    <div class="live" role="status">
      <p>
        <span class="dot" class:on={gateway.apps.length > 0}></span>
        {#if gateway.apps.length}Connected to {appNames(gateway.apps)}{:else}Waiting for the other app: connect it to the controller <b>{gateway.name}</b>{/if}
      </p>
      {#if !devices.controller.connected}<p class="warn">Your Zwift controller isn't connected. Wake it up, or pair it in Devices.</p>{/if}
      <p class="muted">BikeTo let go of your trainer and heart-rate strap, so the other app can use them. They come back when you turn this off or open a ride.</p>
    </div>
  {:else}
    <p class="muted intro">The other app can be on this device or on another one, on the same Wi-Fi.</p>
  {/if}
</div>
<div class="map">
  <Segmented label="Where the buttons are used" options={WHERE} value={where} onchange={(v) => (where = v)} />
  <div class="how">
    <p class="muted">{how}</p>
    <button disabled={isDefault} onclick={reset}>Reset</button>
  </div>
  {#if where === "ride"}
    <ButtonMap table={settings.buttons} actions={ACTIONS} onpick={pickRide} find={!gateway.on} />
  {:else}
    <ButtonMap table={settings.appButtons} actions={appActions(gateway.apps)} onpick={pickApp} find={!gateway.on} />
  {/if}
</div>

<style>
  .map { padding-block: 16px 20px !important; }
  .how { display: flex; align-items: center; justify-content: space-between; gap: 16px; margin: 12px 0 16px; }
  .how p { margin: 0; font-size: 0.92rem; }
  .how button { flex: none; }
  .intro { margin: 0 0 8px 0.5rem; font-size: 0.88rem; }
  .live { margin: 4px 0 8px; padding: 14px 18px; border-radius: 18px; background: var(--high); font-size: 0.94rem; }
  .live p { margin: 0; }
  .live p + p { margin-top: 8px; }
  .live .muted { font-size: 0.88rem; }
  .live .warn { color: var(--warn); }
  .dot { margin-right: 6px; }
  .dot:not(.on) { background: var(--warn); }
  .error { margin: 4px 0 8px 0.5rem; color: var(--bad); }
</style>
