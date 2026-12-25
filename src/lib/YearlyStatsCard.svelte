<script lang="ts">
  // Yearly totals (D-58): cumulative lines over the year, one per year.
  import { shiftDay, type Totals, type YearCurve } from "./analytics";
  import { linear, MONTHS, nearestIndex, shortDate } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";
  import type { Units } from "./settings";
  import { formatMetric, metricValue, niceTicks, seriesMax, stepPath, valueOn, type StatMetric } from "./statsChart";

  let { curves, years, colors, metric, units, today }: {
    curves: YearCurve[];
    /** The years to draw, newest first. */
    years: number[];
    colors: Record<number, string>;
    metric: StatMetric;
    units: Units;
    /** Today: its year, and its day of that year (1–366). */
    today: { year: number; yearDay: number };
  } = $props();

  const DAYS = 366;
  /** First day of each month (non-leap). */
  const MONTH_DAYS = [1, 32, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335];
  const ML = 68;
  const MR = 14;
  const MT = 10;
  const AXIS = 24;

  let width = $state(0);
  /** Taller where there is room. */
  const H = $derived(width >= 720 ? 240 : 150);
  let cursor = $state<number | null>(null);
  const at = $derived(cursor ?? today.yearDay);

  /** Where a year's line ends: today, or 31 December. */
  const lastDay = (year: number) => (year === today.year ? today.yearDay : DAYS);
  const lines = $derived(curves.filter((c) => years.includes(c.year)));
  const value = (t: Totals) => metricValue(t, metric, units);
  const ticks = $derived(niceTicks(seriesMax(lines.flatMap((c) => c.points.map(([, t]) => value(t))))));
  const x = $derived(linear(1, DAYS, ML, Math.max(ML + 1, width - MR)));
  const y = $derived(linear(0, ticks[ticks.length - 1], MT + H, MT));
  const narrow = $derived(width < 420);
  const reading = $derived(
    lines.flatMap((c) => {
      const t = at <= lastDay(c.year) ? valueOn(c.points, at) : null;
      return t ? [{ year: c.year, v: value(t) }] : [];
    }),
  );

  function onPointer(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    cursor = nearestIndex(DAYS, e.clientX - r.left, ML, width - MR) + 1;
  }
  const onKey = scrubKey((dir) => {
    const next = stepIndex(at - 1, dir * 7, DAYS) + 1;
    if (next === at) return false;
    cursor = next;
    return true;
  });
</script>

<div class="readout" aria-live="polite">
  <span class="when">{shortDate(shiftDay("2025-01-01", Math.min(at, 365) - 1))}</span>
  {#each reading as r (r.year)}
    <span class="kv"><i style:background={colors[r.year]}></i>{r.year} <b>{formatMetric(r.v, metric, units)}</b></span>
  {/each}
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:clientWidth={width} tabindex="0" role="group" onkeydown={onKey} aria-label="Cumulative totals by year. Left and right move by a week.">
  {#if width}
    <svg {width} height={MT + H + AXIS} role="presentation" onpointermove={onPointer} onpointerdown={onPointer}>
      <rect {width} height={MT + H + AXIS} fill="transparent" />
      {#each ticks as t (t)}
        <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 8} y={y(t) + 4} text-anchor="end">{formatMetric(t, metric, units)}</text>
      {/each}
      {#each MONTH_DAYS as d, i (d)}
        <text class="tick" x={x(d + 15)} y={MT + H + 18} text-anchor="middle">{narrow ? MONTHS[i][0] : MONTHS[i]}</text>
      {/each}
      <line class="cursor" x1={x(at)} x2={x(at)} y1={MT} y2={MT + H} />
      {#each [...lines].reverse() as c (c.year)}
        <path class="line" style:stroke={colors[c.year]} d={stepPath(c.points.map(([n, t]) => [n, value(t)]), lastDay(c.year), x, y)} />
      {/each}
      {#each reading as r (r.year)}
        <circle class="pt" style:fill={colors[r.year]} cx={x(at)} cy={y(r.v)} r="4.5" />
      {/each}
    </svg>
  {/if}
</div>

<style>
  .readout { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0.2rem 1.1rem; min-height: 1.6rem; margin-bottom: 0.3rem; color: var(--muted); font-size: 0.85rem; }
  .when { color: var(--text); font-weight: 600; min-width: 3.6rem; }
  .kv { display: inline-flex; align-items: baseline; gap: 0.35rem; }
  .kv i { width: 12px; height: 12px; border-radius: 4px; align-self: center; }
  .kv b { color: var(--text); font-weight: 600; font-variant-numeric: tabular-nums; }
  .chart { border-radius: 8px; touch-action: pan-y; }
  svg { display: block; }
  .grid { stroke: var(--line); stroke-width: 1; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .cursor { stroke: var(--now); stroke-width: 2; opacity: 0.5; }
  .line { fill: none; stroke-width: 3; stroke-linejoin: round; stroke-linecap: round; }
  .pt { stroke: var(--low); stroke-width: 2; }
</style>
