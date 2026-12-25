<script lang="ts">
  // The ride against an earlier one: their figures side by side and the difference in a sentence.
  // Another ride can be picked; the earlier one opens from its date.
  import { dayOf } from "./analytics";
  import { datedLabel } from "./dashboardView";
  import { compareRows, type Comparison } from "./rideInsight";

  let { comparison, onopen, onpick }: { comparison: Comparison; onopen: (id: string) => void; onpick: () => void } = $props();

  const today = dayOf();
  const day = (ms: number) => datedLabel(dayOf(ms), today).replace(/^\S+ /, "");
  const rows = $derived(compareRows(comparison));
</script>

<h2>Against {comparison.then.name}</h2>
<table>
  <thead><tr><td></td>
    <th scope="col"><button onclick={() => onopen(comparison.then.id)} aria-label="Open the ride of {day(comparison.then.startTime)}">{day(comparison.then.startTime)}</button></th>
    <th scope="col">{comparison.now.startTime > comparison.then.startTime ? "This ride" : day(comparison.now.startTime)}</th></tr></thead>
  <tbody>{#each rows as r (r.label)}<tr><th scope="row">{r.label}</th><td>{r.then}</td><td><b>{r.now}</b></td></tr>{/each}</tbody>
</table>
{#if comparison.says}<p>{comparison.says}</p>{/if}
<button class="other" onclick={onpick}>Compare with another ride</button>

<style>
  h2 { margin: 0 0 4px; font-size: 1.06rem; overflow-wrap: anywhere; }
  table { width: 100%; max-width: 560px; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  td, th { padding: 7px 0 7px 10px; text-align: right; font-weight: 400; }
  th { color: var(--muted); font-size: 0.94rem; }
  tbody th { padding-left: 0; text-align: left; }
  td b { font-size: 1.06rem; }
  thead button { min-height: 40px; padding: 0 14px; border-radius: 20px; color: var(--primary); font-size: 0.94rem; margin-right: -14px; background: transparent; font-weight: 600; }
  p { margin: 10px 0 0; font-weight: 500; }
  .other { width: 100%; max-width: 560px; min-height: 48px; margin-top: 16px; }
</style>
