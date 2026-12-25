<script lang="ts">
  // The best efforts of one ride: a bar per duration, as high as its power and in its zone's colour.
  // The figures are written out, so nothing depends on colour or height.
  import type { Best } from "./analytics";
  import { ZONES, zoneIndex } from "./chart";
  import { curveTickLabel, durationLabel } from "./dashboardView";

  let { bests, ftpW, weightKg }: { bests: Best[]; ftpW: number | null | undefined; weightKg: number | null | undefined } = $props();

  const max = $derived(Math.max(1, ...bests.map((b) => b.watts)));
  const bars = $derived(bests.map((b) => ({
    s: b.durationS,
    watts: Math.round(b.watts),
    perKg: weightKg ? (b.watts / weightKg).toFixed(1) : null,
    pct: (b.watts / max) * 100,
    zone: ftpW ? ZONES[zoneIndex(b.watts / ftpW)] : null,
  })));
</script>

<div>
<p aria-hidden="true">In watts{weightKg ? ", then W/kg" : ""}</p>
<ul aria-label="Best efforts">
  {#each bars as b (b.s)}
    <li>
      <span class="bar" title={b.zone ? `${b.zone.name} ${b.zone.label}` : undefined}>
        <b>{b.watts}<small>&nbsp;W</small></b>
        <i style:height="{b.pct}%" style:background={b.zone?.color ?? "var(--primary)"} class:zone={b.zone}></i>
      </span>
      <span class="dur"><span class="long">{durationLabel(b.s)}</span><span class="short" aria-hidden="true">{curveTickLabel(b.s)}</span></span>
      {#if b.perKg}<span class="kg">{b.perKg}<small>&nbsp;W/kg</small></span>{/if}
    </li>
  {/each}
</ul>
</div>

<style>
  div { container-type: inline-size; }
  /* On a phone the units are said once and the durations are short. */
  p, .short { display: none; }
  p { margin: -8px 0 4px; color: var(--muted); font-size: 0.88rem; }
  ul { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 8px; margin: 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  li { display: flex; flex-direction: column; align-items: center; min-width: 0; text-align: center; }
  /* The figure rides on its bar: the bar takes its share of what the figure leaves. */
  .bar { display: flex; flex-direction: column; justify-content: flex-end; align-items: center; width: 100%; height: 170px; padding-top: 30px; box-sizing: border-box; }
  .bar b { margin-top: -30px; height: 30px; font-size: 1.3rem; line-height: 30px; font-weight: 700; white-space: nowrap; }
  .bar i { flex: none; width: 100%; max-width: 88px; min-height: 6px; border-radius: 10px; }
  .bar i.zone { filter: var(--zone-filter); }
  .dur { margin-top: 8px; font-weight: 600; font-size: 0.92rem; white-space: nowrap; }
  .kg, small { color: var(--muted); font-weight: 400; }
  .kg { font-size: 0.88rem; white-space: nowrap; }
  small { font-size: 0.82rem; }
  @container (max-width: 640px) {
    li { margin-inline: -2px; }
    .bar b { font-size: 1rem; }
    .bar i { border-radius: 8px; }
    .dur, .kg { font-size: 0.82rem; }
    small { display: none; }
    p, .short { display: block; }
    .long { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  }
</style>
