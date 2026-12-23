<script lang="ts">
  // Badge(s) naming the controller button(s) bound to an action. Hidden without a controller.
  // Reads the live button table, so it follows a remap in Settings.
  import type { Action } from "./input";
  import { buttonsFor } from "./buttonHints";
  import { settings } from "./stores/settings.svelte";
  import { devices } from "./stores/devices.svelte";
  import ButtonGlyph from "./ButtonGlyph.svelte";

  let { action, actions }: { action?: Action; actions?: Action[] } = $props();
  const list = $derived.by(() => {
    const all = actions ?? (action ? [action] : []);
    return [...new Set(all.flatMap((a) => buttonsFor(settings.buttons, a)))];
  });
</script>

{#if devices.controller.connected && list.length}
  <span class="hint">{#each list as b (b)}<ButtonGlyph button={b} />{/each}</span>
{/if}

<style>
  .hint { display: inline-flex; gap: 0.2rem; align-items: center; }
</style>
