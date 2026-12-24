<script lang="ts">
  // Settings › Controller: what the buttons do during a ride (D-36).
  import ButtonMap from "./ButtonMap.svelte";
  import type { Button } from "./devices";
  import type { Action } from "./input";
  import { ACTIONS, defaultTable, isDefaultTable, remapProblem, withBinding } from "./settings";
  import { devices } from "./stores/devices.svelte";
  import { saveButtonTable, settings } from "./stores/settings.svelte";

  let { onflash }: { onflash: (text: string, bad?: boolean) => void } = $props();

  async function pick(b: Button, a: Action | null): Promise<string | null> {
    const next = withBinding(settings.buttons, b, a);
    const problem = remapProblem(next);
    if (problem) return problem;
    try {
      await saveButtonTable(next);
      onflash("Saved");
      return null;
    } catch (e) {
      return `Not saved: ${e instanceof Error ? e.message : e}`;
    }
  }
  const reset = () => saveButtonTable(defaultTable()).then(() => onflash("Default buttons"), (e) => onflash(`Not saved: ${e}`, true));
</script>

<div>
  <div class="map">
    <div class="top">
      <h3>During a ride</h3>
      <button disabled={isDefaultTable(settings.buttons)} onclick={reset}>Reset</button>
    </div>
    <p class="muted">{devices.controller.connected ? "Press a button on the controller, or tap it here, to change what it does." : "Tap a button to change what it does. With the controller connected, you can also press it."}</p>
    <ButtonMap table={settings.buttons} actions={ACTIONS} onpick={pick} />
  </div>
</div>

<style>
  .map { padding: 4px 0 8px; }
  .top { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 48px; }
  h3 { margin: 0; font-size: 1.12rem; }
  p { margin: 4px 0 16px; font-size: 0.92rem; }
</style>
