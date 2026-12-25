<script lang="ts">
  // Monthly totals (D-58): for each month, a bar per year shown (oldest first). Hover, tap or
  // use left/right to read a month across those years.
  import type { MonthTotal } from "./analytics";
  import { MONTHS } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";
  import type { Units } from "./settings";
  import { formatMetric, metricValue, seriesMax, type StatMetric } from "./statsChart";

  let { months, years, colors, metric, units, now }: {
    months: MonthTotal[];
    /** The years to draw, newest first. */
    years: number[];
    colors: Record<number, string>;
    metric: StatMetric;
    units: Units;
    /** The current month (1–12), where the cursor starts, and its year. */
    now: { year: number; month: number };
  } = $props();

  const MT = 10;
  const AXIS = 24;

  let width = $state(0);
  /** Taller where there is room. */
  const H = $derived(width >= 720 ? 240 : 150);
  let cursor = $state<number | null>(null);
  const at = $derived(cursor ?? now.month - 1);

  const lines = $derived(
    years.map((year) => ({
      year,
      values: months.filter((m) => m.year === year).map((m) => metricValue(m.totals, metric, units)),
    })),
  );
  const max = $derived(Math.max(1e-9, seriesMax(lines.flatMap((l) => l.values))));
  const slot = $derived(width / 12);
  const group = $derived(slot * 0.74);
  const bar = $derived(group / Math.max(1, lines.length));
  const height = (v: number) => (v > 0 ? Math.max(3, (v / max) * H) : 0);

  function onPointer(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    cursor = Math.max(0, Math.min(11, Math.floor((e.clientX - r.left) / Math.max(1, slot))));
  }
  const onKey = scrubKey((dir) => {
    const next = stepIndex(at, dir, 12);
    if (next === at) return false;
    cursor = next;
    return true;
  });
</script>

<div class="readout" aria-live="polite">
  <span class="when">{MONTHS[at]}</span>
  {#each lines as l (l.year)}
    {#if l.values[at] != null}
      <span class="kv"><i style:background={colors[l.year]}></i>{l.year} <b>{formatMetric(l.values[at], metric, units)}</b></span>
    {/if}
  {/each}
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:clientWidth={width} tabindex="0" role="group" onkeydown={onKey} aria-label="Monthly totals. Left and right move the month.">
  {#if width}
    <svg {width} height={MT + H + AXIS} role="presentation" onpointermove={onPointer} onpointerdown={onPointer}>
      <rect {width} height={MT + H + AXIS} fill="transparent" />
      <rect class="cursor" x={at * slot} y="0" width={slot} height={MT + H + AXIS} rx="10" />
      {#each MONTHS as m, i (m)}
        <text class="tick" class:on={i === at} x={(i + 0.5) * slot} y={MT + H + 18} text-anchor="middle">{slot < 34 ? m[0] : m}</text>
        {#each [...lines].reverse() as l, k (l.year)}
          {@const h = height(l.values[i] ?? 0)}
          <rect class:now={l.year === now.year && i === now.month - 1} style:fill={colors[l.year]} x={i * slot + (slot - group) / 2 + k * bar} width={Math.max(1, bar - 2)} y={MT + H - h} height={h} rx={Math.min(5, bar / 3)} />
        {/each}
      {/each}
    </svg>
  {/if}
</div>

<style>
  .readout { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.2rem 1.1rem; min-height: 1.6rem; margin-bottom: 0.3rem; color: var(--muted); font-size: 0.85rem; }
  .when { color: var(--text); font-weight: 600; min-width: 2.4rem; }
  .kv { display: inline-flex; align-items: baseline; gap: 0.35rem; }
  .kv i { width: 12px; height: 12px; border-radius: 4px; align-self: center; }
  .kv b { color: var(--text); font-weight: 600; font-variant-numeric: tabular-nums; }
  .chart { border-radius: 8px; touch-action: pan-y; }
  svg { display: block; }
  .tick { fill: var(--muted); font-size: 13px; }
  .tick.on { fill: var(--text); font-weight: 600; }
  .cursor { fill: var(--high); }
  .now { fill: var(--now) !important; }
</style>
