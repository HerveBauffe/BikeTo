<script lang="ts" module>
  export interface Part { label: string; seconds: number; color: string; detail?: string; note?: string }
  /** A reference split drawn as a thin bar under the real one (same colours), e.g. a target. */
  export interface Reference { label: string; pct: number[]; title?: string }
</script>

<script lang="ts">
  // One whole split into parts (time in zones, polarization): a 28 px segmented bar with the
  // share printed inside the parts wide enough for it, an optional thin reference bar under it (same colours, e.g. the target split), and a
  // legend listing every part (name, share, detail) so nothing depends on colour or hover.
  import { pctLabel, shares } from "./dashboardView";

  let { parts, reference, label }: { parts: Part[]; reference?: Reference; label: string } = $props();

  const pct = $derived(shares(parts.map((p) => p.seconds)));
  const aria = $derived(`${label}: ${parts.map((p, i) => `${p.label} ${pctLabel(pct[i])}`).join(", ")}`);
</script>

<div class="wrap">
  <div class="bar" role="img" aria-label={aria}>
    {#each parts as p, i (p.label)}
      {#if pct[i] > 0}
        <div class="part" style:flex-grow={pct[i]} style:background={p.color} title={`${p.label}: ${pctLabel(pct[i])}${p.detail ? `, ${p.detail}` : ""}`}>
          {#if pct[i] >= 9}<span>{pctLabel(pct[i])}</span>{/if}
        </div>
      {/if}
    {/each}
  </div>
  {#if reference}
    <div class="ref" title={reference.title}>
      <div class="ref-bar" aria-hidden="true">
        {#each parts as p, i (p.label)}
          {#if (reference.pct[i] ?? 0) > 0}
            <div style:flex-grow={reference.pct[i]} style:background={p.color}></div>
          {/if}
        {/each}
      </div>
      <span class="ref-label">{reference.label}</span>
    </div>
  {/if}
  <ul class="legend">
    {#each parts as p, i (p.label)}
      <li>
        <i style:background={p.color}></i>
        <b>{pctLabel(pct[i])}</b>
        <span>{p.label}</span>
        {#if p.detail}<span class="muted">{p.detail}</span>{/if}
        {#if p.note}<span class="note">{p.note}</span>{/if}
      </li>
    {/each}
  </ul>
</div>

<style>
  .bar { display: flex; gap: 3px; height: 26px; filter: var(--zone-filter); }
  /* Width = share only (flex-basis 0, no padding): the label is drawn over the part, so text never
     widens a segment and both bars use the same scale. */
  .part { flex: 1 1 0; min-width: 4px; border-radius: 7px; position: relative; overflow: hidden; }
  .part span { position: absolute; left: 0.4rem; top: 50%; transform: translateY(-50%); color: #16181d; font-size: 0.78rem; font-weight: 600; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .ref { margin-top: 5px; }
  .ref-label { display: block; margin-top: 2px; font-size: 0.7rem; color: var(--muted); }
  .ref-bar { display: flex; gap: 2px; height: 8px; opacity: 0.55; filter: var(--zone-filter); }
  .ref-bar div { flex: 1 1 0; min-width: 3px; border-radius: 3px; }
  .legend { list-style: none; margin: 0.75rem 0 0; padding: 0; display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; font-size: 0.85rem; }
  .legend li { display: inline-flex; align-items: center; gap: 0.35rem; }
  .legend i { width: 10px; height: 10px; border-radius: 5px; filter: var(--zone-filter); }
  .legend b { font-variant-numeric: tabular-nums; }
  .note { font-size: 0.78rem; color: var(--muted); }
</style>
