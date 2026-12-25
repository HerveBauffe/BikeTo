<script lang="ts">
  // Pick a ride to compare with: the rides with power, newest first, those ridden in the same place on top.
  import type { Activity } from "./activities";
  import { SPORTS, dateOfMs } from "./dashboardView";
  import { effortLength } from "./rideInsight";
  import Sheet from "./Sheet.svelte";
  import { isCycling } from "./wear";

  let { ride, rides, onpick, onclose }: { ride: Activity; rides: Activity[]; onpick: (id: string) => void; onclose: () => void } = $props();

  let shown = $state(30);
  const indoors = $derived(ride.sport === "indoorCycling");
  const all = $derived(rides.filter((a) => a.id !== ride.id && isCycling(a.sport) && a.avgPowerW != null)
    .sort((a, b) => Number((b.sport === "indoorCycling") === indoors) - Number((a.sport === "indoorCycling") === indoors) || b.startTime - a.startTime));
  const sub = (a: Activity) => [dateOfMs(a.startTime), SPORTS[a.sport], a.sport === "indoorCycling" && a.analysis?.reps ? `${a.analysis.reps.count} × ${effortLength(a.analysis.reps.lengthS)}` : null].filter(Boolean).join(", ");
</script>

<Sheet label="Compare with" {onclose}>
  <h2>Compare with</h2>
  {#if !all.length}<p class="muted">No other ride with power yet.</p>{/if}
  <ul>
    {#each all.slice(0, shown) as a (a.id)}
      <li><button onclick={() => onpick(a.id)}><span><b>{a.name}</b><span class="muted">{sub(a)}</span></span><span class="w">{Math.round(a.avgPowerW!)} W</span></button></li>
    {/each}
  </ul>
  {#if all.length > shown}<button class="more" onclick={() => (shown += 50)}>Show more</button>{/if}
</Sheet>

<style>
  h2 { margin: 0 0 12px; font-size: 1.3rem; }
  ul { display: grid; gap: 3px; margin: 0; padding: 0; list-style: none; }
  li button { display: flex; align-items: center; justify-content: space-between; gap: 12px; width: 100%; min-height: 60px; padding: 8px 18px; border-radius: 8px; text-align: left; }
  li:first-child button { border-radius: 20px 20px 8px 8px; }
  li:last-child button { border-radius: 8px 8px 20px 20px; }
  li button > span:first-child { display: grid; min-width: 0; }
  b { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .muted { font-size: 0.88rem; font-weight: 400; }
  .w { flex: none; font-variant-numeric: tabular-nums; }
  .more { width: 100%; min-height: 48px; margin-top: 12px; }
</style>
