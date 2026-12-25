<script lang="ts">
  // The hard efforts of a ride: a bar per effort (or per set of short ones), in its zone's colour, with
  // the planned power as a mark. Amber figures are under the plan, as in the step table (D-55).
  import { ZONES, zoneIndex } from "./chart";
  import { effortRows, effortsTitle, type Efforts } from "./rideInsight";

  let { efforts, ftpW }: { efforts: Efforts; ftpW: number | null } = $props();

  const rows = $derived(effortRows(efforts));
  const top = $derived(Math.max(1, ...rows.map((r) => Math.max(r.watts ?? 0, r.target ?? 0))) * 1.05);
  const planned = $derived(rows.some((r) => r.target != null));
  const hr = $derived(rows.some((r) => r.hr != null));
  const sets = $derived(rows.length > 0 && rows[0].label.includes("×"));
</script>

<h2>{effortsTitle(efforts)}</h2>
{#if planned}<p class="muted">The mark is the planned power</p>{/if}
<ol class:sets class:nohr={!hr}>
  {#each rows as r, i (i)}
    <li>
      <span class="label">{r.label}</span>
      <span class="bar" aria-hidden="true">
        {#if r.watts != null}<i style:width="{(r.watts / top) * 100}%" style:background={ftpW ? ZONES[zoneIndex(r.watts / ftpW)].color : "var(--primary)"}></i>{/if}
        {#if r.target != null}<u style:left="{(r.target / top) * 100}%"></u>{/if}
      </span>
      {#if r.watts == null}<span class="out">{r.ridden ? "No power" : "Not ridden"}</span>
      {:else}
        <b class:under={r.under}>{Math.round(r.watts)} W{#if r.under}<span class="sr"> under the plan</span>{/if}</b>
        {#if hr}<span class="hr">{r.hr == null ? "—" : `${Math.round(r.hr)} bpm`}</span>{/if}
      {/if}
    </li>
  {/each}
</ol>

<style>
  h2 { margin: 0; font-size: 1.06rem; }
  p { margin: 2px 0 0; font-size: 0.88rem; }
  ol { margin: 12px 0 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  li { display: grid; grid-template-columns: 1.2rem minmax(0, 1fr) 3.7rem 4.4rem; gap: 12px; align-items: center; min-height: 34px; }
  .sets li { grid-template-columns: 5rem minmax(0, 1fr) 3.7rem 4.4rem; }
  .nohr li { grid-template-columns: 1.2rem minmax(0, 1fr) 3.7rem; }
  .sets.nohr li { grid-template-columns: 5rem minmax(0, 1fr) 3.7rem; }
  .label { white-space: nowrap; }
  .bar { position: relative; height: 14px; border-radius: 7px; background: var(--high); }
  .bar i { display: block; height: 100%; border-radius: 7px; filter: var(--zone-filter); }
  .bar u { position: absolute; top: -4px; bottom: -4px; width: 3px; margin-left: -1.5px; border-radius: 2px; background: var(--now); }
  b { text-align: right; }
  .under { color: var(--warn); }
  .hr, .out { color: var(--muted); text-align: right; white-space: nowrap; }
  .out { grid-column: 3 / -1; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  @media (max-width: 400px) { li { gap: 8px; } }
</style>
