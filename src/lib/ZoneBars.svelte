<script lang="ts" module>
  export interface ZoneRow { name: string; label: string; range?: string; seconds: number; color: string }
</script>

<script lang="ts">
  // Time in zones: a horizontal bar per zone, with its time and share. The longest zone fills
  // the width. Each row is written out, so nothing depends on colour.
  import { clock } from "./format";
  import { pctLabel, shares } from "./dashboardView";

  let { rows, label }: { rows: ZoneRow[]; label: string } = $props();

  const pct = $derived(shares(rows.map((r) => r.seconds)));
  const most = $derived(Math.max(1, ...rows.map((r) => r.seconds)));
</script>

<ul aria-label={label}>
  {#each rows as r, i (r.name)}
    <li class:none={!r.seconds}>
      <b>{r.name}</b>
      <span class="what">{r.label}{#if r.range}<small>{r.range}</small>{/if}</span>
      <span class="time">{clock(r.seconds)}</span>
      <span class="pct">{pctLabel(pct[i])}</span>
      <span class="track" aria-hidden="true"><i style:width="{(r.seconds / most) * 100}%" style:background={r.color}></i></span>
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 12px; }
  li { display: grid; grid-template-columns: 1.6rem minmax(0, 1fr) auto 3rem; align-items: baseline; gap: 5px 8px; font-variant-numeric: tabular-nums; }
  .what { color: var(--muted); font-size: 0.92rem; }
  small { margin-left: 8px; font-size: 0.82rem; white-space: nowrap; }
  .time { font-weight: 600; }
  .pct { color: var(--muted); font-size: 0.92rem; text-align: right; }
  .track { grid-column: 1 / -1; height: 12px; border-radius: 6px; background: var(--high); overflow: hidden; }
  i { display: block; height: 100%; min-width: 4px; border-radius: 0 6px 6px 0; filter: var(--zone-filter); }
  .none b, .none .time { color: var(--muted); font-weight: 400; }
  .none i { display: none; }
</style>
