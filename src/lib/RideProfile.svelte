<script lang="ts">
  // A ride drawn small, for the Calendar: its power against FTP, or its heart rate, in zone colours.
  import type { RideProfile } from "./analytics";
  import { ZONES } from "./chart";

  let { profile }: { profile: RideProfile } = $props();

  /** An easy ride stays low: the top is at least FTP, or the maximum heart rate. */
  const top = $derived(Math.max(1, ...profile.steps.map((s) => s?.level ?? 0)));
</script>

<svg viewBox="0 0 {profile.steps.length} 1" preserveAspectRatio="none" aria-hidden="true">
  {#each profile.steps as s, i (i)}
    {#if s}{@const h = Math.max(0.04, s.level / top)}<rect x={i} y={1 - h} width="1.03" height={h} fill={ZONES[s.zone].color} />{/if}
  {/each}
</svg>

<style>
  svg { display: block; width: 100%; height: 100%; border-radius: 4px; filter: var(--zone-filter); }
</style>
