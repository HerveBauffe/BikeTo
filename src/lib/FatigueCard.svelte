<script lang="ts">
  // Fatigue resistance: the best power of the last year once 1,000 kJ (and 1,500 kJ) are in the legs,
  // as a share of the best fresh one. The figures are written out next to the bars.
  import type { Fatigue } from "./analytics";
  import { durationText } from "./calendarView";
  import { durationLabel } from "./dashboardView";

  let { data }: { data: Fatigue } = $props();

  const more = $derived(data.rows.some((r) => r.after1500W != null));
  const rows = $derived(data.rows.map((r) => ({ ...r, share: (r.after1000W / r.freshW) * 100, share2: r.after1500W == null ? null : (r.after1500W / r.freshW) * 100 })));
  /** The longest duration says the most about a long ride. */
  const main = $derived(rows[rows.length - 1]);
</script>

<h2>When tired</h2>
<p class="hero"><b>{Math.round(main.share)} %</b><span>of your best {durationLabel(main.durationS)} power is left after 1,000 kJ</span></p>
<table>
  <thead><tr><td></td><th scope="col">Fresh</th><th scope="col">1,000 kJ</th>{#if more}<th scope="col">1,500 kJ</th>{/if}</tr></thead>
  <tbody>
    {#each rows as r (r.durationS)}
      <tr>
        <th scope="row">{durationLabel(r.durationS)}</th>
        <td>{Math.round(r.freshW)}&nbsp;W</td>
        <td><b>{Math.round(r.after1000W)}&nbsp;W</b><small>{Math.round(r.share)} %</small></td>
        {#if more}<td>{#if r.after1500W == null}—{:else}{Math.round(r.after1500W)}&nbsp;W<small>{Math.round(r.share2!)} %</small>{/if}</td>{/if}
      </tr>
    {/each}
  </tbody>
</table>
<p class="muted">From your {data.rides} rides past 1,000 kJ in the last year. That is about {durationText(data.minutes)} of riding for you.</p>

<style>
  h2 { margin: 0; font-size: 1.12rem; font-weight: 600; }
  p { margin: 0; }
  .hero { display: flex; align-items: baseline; flex-wrap: wrap; gap: 0 12px; margin: 10px 0 12px; }
  .hero b { font-size: 2.6rem; line-height: 1.1; font-weight: 800; letter-spacing: -0.02em; white-space: nowrap; }
  .hero span { color: var(--muted); font-weight: 600; }
  table { width: 100%; max-width: 560px; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  th, td { padding: 8px 0 8px 8px; text-align: right; font-weight: 400; vertical-align: baseline; }
  tbody th { padding-left: 0; text-align: left; font-weight: 600; white-space: nowrap; }
  thead th { color: var(--muted); font-size: 0.88rem; }
  td b { font-weight: 700; }
  small { display: inline-block; min-width: 3rem; white-space: nowrap; color: var(--muted); font-size: 0.88rem; }
  .muted { margin-top: 10px; font-size: 0.88rem; }
</style>
