<script lang="ts">
  // Every year's totals (D-58), with the change from the year before; the current year is held
  // against the same date last year.
  import type { YearRow } from "./analytics";
  import type { Units } from "./settings";
  import { change, formatMetric, metricValue, type StatMetric } from "./statsChart";

  let { rows, units }: { rows: YearRow[]; units: Units } = $props();

  const COLUMNS: { metric: StatMetric; label: string }[] = [
    { metric: "distance", label: "Distance" },
    { metric: "ascent", label: "Elevation" },
    { metric: "time", label: "Moving time" },
  ];
</script>

<div class="scroll">
  <table>
    <thead>
      <tr><th scope="col">Year</th>{#each COLUMNS as c (c.metric)}<th scope="col">{c.label}</th>{/each}</tr>
    </thead>
    <tbody>
      {#each rows as row (row.year)}
        <tr>
          <th scope="row">
            {row.year}
            {#if row.toDate && row.previous}<small>vs same date {row.year - 1}</small>{/if}
          </th>
          {#each COLUMNS as c (c.metric)}
            {@const now = metricValue(row.totals, c.metric, units)}
            {@const diff = change(now, row.previous && metricValue(row.previous, c.metric, units))}
            <td>
              {formatMetric(now, c.metric, units)}
              {#if diff}
                <span class="diff {diff.dir}"><span aria-hidden="true">{diff.dir === "up" ? "↑" : diff.dir === "down" ? "↓" : "="}</span><span class="sr">{diff.dir === "up" ? "up" : diff.dir === "down" ? "down" : "same"}</span> {diff.label}</span>
              {:else}
                <span class="diff">—</span>
              {/if}
            </td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .scroll { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  th, td { padding: 0.55rem 0.5rem; text-align: right; vertical-align: top; white-space: nowrap; }
  th:first-child { text-align: left; padding-left: 0; }
  thead th { color: var(--muted); font-size: 0.85rem; font-weight: 500; }
  tbody tr { border-top: 1px solid var(--line); }
  th small { display: block; color: var(--muted); font-weight: 400; }
  .diff { display: block; font-size: 0.8rem; color: var(--muted); }
  .diff.up { color: var(--primary); }
  .diff.down { color: var(--bad); }
  @media (max-width: 520px) {
    table { font-size: 0.82rem; }
    th, td { padding: 0.5rem 0.25rem; }
    th small { white-space: normal; }
    .diff { font-size: 0.72rem; }
  }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
