<script lang="ts">
  // Weekly totals (D-58): a bar per week, half a year at a time, with a strip of every week below.
  // Drag the chart or tap the strip to move through time; tap a bar (or use left/right) to read its week.
  import type { WeekTotal } from "./analytics";
  import { shiftDay } from "./analytics";
  import Icon from "./Icon.svelte";
  import { linear, linePath, shortDate } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";
  import type { Units } from "./settings";
  import { clampEnd, formatMetric, metricValue, niceTicks, seriesMax, type StatMetric } from "./statsChart";

  let { weeks, sport, metric, units }: { weeks: WeekTotal[]; sport: string; metric: StatMetric; units: Units } = $props();

  let width = $state(0);
  const VISIBLE = $derived(width && width < 600 ? 12 : 26);
  const H = 170;
  const MT = 8;
  const AXIS = 24;
  const STRIP = 40;

  /** Last visible week; null = the current one. */
  let wantedEnd = $state<number | null>(null);
  let cursor = $state<number | null>(null);
  // Another sport has other weeks; a mere refresh keeps the place.
  $effect(() => {
    void sport;
    wantedEnd = null;
    cursor = null;
  });

  const total = $derived(weeks.length);
  const values = $derived(weeks.map((w) => metricValue(w.totals, metric, units)));
  const end = $derived(clampEnd(wantedEnd ?? total - 1, total, VISIBLE));
  const from = $derived(Math.max(0, end - VISIBLE + 1));
  const n = $derived(end - from + 1);
  /** Room of one week, and its bar inside it. */
  const slot = $derived(width / Math.max(1, n));
  const bar = $derived(Math.max(2, slot - Math.min(10, slot * 0.25)));
  const x = (i: number) => i * slot + (slot - bar) / 2;
  const top = $derived(Math.max(1e-9, seriesMax(values.slice(from, end + 1))));
  const height = (v: number) => (v > 0 ? Math.max(4, (v / top) * H) : 2);
  /** Dates under the first, the middle and the last bar. */
  const dated = $derived([...new Set([0, Math.floor((n - 1) / 2), n - 1])]);

  const at = $derived(cursor != null && cursor >= from && cursor <= end ? cursor : end);
  const week = $derived(weeks[at]);

  // Whole-history strip
  const sx = $derived(linear(0, Math.max(1, total - 1), 0, Math.max(1, width)));
  const sy = $derived(linear(0, Math.max(1e-9, seriesMax(values)), STRIP - 1, 4));
  const strip = $derived(total > 1 ? `${linePath(values, sx, sy)}L${sx(total - 1)},${STRIP}L0,${STRIP}Z` : "");

  function move(to: number) {
    wantedEnd = clampEnd(to, total, VISIBLE);
  }

  // Drag pans, a tap reads a week.
  let drag: { x: number; end: number; moved: boolean } | null = null;
  function down(e: PointerEvent) {
    drag = { x: e.clientX, end, moved: false };
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
  }
  function dragged(e: PointerEvent) {
    if (!drag) return;
    const dx = e.clientX - drag.x;
    if (Math.abs(dx) > 6) drag.moved = true;
    if (drag.moved) move(drag.end - Math.round(dx / Math.max(1, slot)));
  }
  function up(e: PointerEvent) {
    if (drag && !drag.moved) {
      const px = e.clientX - (e.currentTarget as Element).getBoundingClientRect().left;
      cursor = from + Math.max(0, Math.min(n - 1, Math.floor(px / Math.max(1, slot))));
    }
    drag = null;
  }

  let stripping = false;
  function jump(e: PointerEvent) {
    const r = (e.currentTarget as Element).getBoundingClientRect();
    const i = Math.round(((e.clientX - r.left) / Math.max(1, r.width)) * (total - 1));
    move(i + Math.floor(VISIBLE / 2));
  }

  const onKey = scrubKey((dir) => {
    const next = stepIndex(at, dir, total);
    if (next === at) return false;
    cursor = next;
    if (next < from) move(next + VISIBLE - 1);
    else if (next > end) move(next);
    return true;
  });
</script>

<div class="top">
  <h2>Weekly</h2>
  {#if total > VISIBLE}
    <div class="nav">
      <button aria-label="Earlier weeks" disabled={from === 0} onclick={() => move(end - VISIBLE)}><Icon name="left" size={20} /></button>
      <button aria-label="Later weeks" disabled={end === total - 1} onclick={() => move(end + VISIBLE)}><Icon name="chevron" size={20} /></button>
    </div>
  {/if}
</div>
<p class="readout" aria-live="polite">
  {#if week}
    <b>{formatMetric(values[at], metric, units)}</b>
    <span>{at === total - 1 ? "this week" : `${shortDate(week.start)} to ${shortDate(shiftDay(week.start, 6))} ${shiftDay(week.start, 6).slice(0, 4)}`}, {week.totals.count} {week.totals.count === 1 ? "activity" : "activities"}</span>
  {/if}
</p>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:clientWidth={width} tabindex="0" role="group" onkeydown={onKey} aria-label="Weekly totals. Left and right move the week.">
  {#if width}
    <svg
      {width} height={MT + H + AXIS} role="presentation" class="plot"
      onpointerdown={down} onpointermove={dragged} onpointerup={up} onpointercancel={() => (drag = null)}
    >
      <rect {width} height={MT + H + AXIS} fill="transparent" />
      {#each weeks.slice(from, end + 1) as w, i (w.start)}
        {@const h = height(values[from + i])}
        <rect class="bar" class:now={from + i === total - 1} class:dim={from + i !== at && at !== total - 1} x={x(i)} width={bar} y={MT + H - h} height={h} rx={Math.min(7, bar / 3, h / 2)} />
        {#if dated.includes(i)}
          <text class="tick" x={i === 0 ? 0 : i === n - 1 ? width : x(i) + bar / 2} y={MT + H + 18} text-anchor={i === 0 ? "start" : i === n - 1 ? "end" : "middle"}>{shortDate(w.start)}</text>
        {/if}
      {/each}
    </svg>
    {#if total > VISIBLE}
      <svg
        {width} height={STRIP} class="strip" role="presentation"
        onpointerdown={(e) => { stripping = true; e.currentTarget.setPointerCapture(e.pointerId); jump(e); }}
        onpointermove={(e) => stripping && jump(e)}
        onpointerup={() => (stripping = false)} onpointercancel={() => (stripping = false)}
      >
        <rect class="base" {width} height={STRIP} rx="6" />
        <path class="area" d={strip} />
        <rect class="window" x={Math.min(sx(from), width - 10)} width={Math.max(10, sx(end) - sx(from))} height={STRIP - 2} y="1" rx="6" />
      </svg>
    {/if}
  {/if}
</div>

<style>
  .top { display: flex; align-items: center; justify-content: space-between; min-height: 44px; }
  h2 { margin: 0; font-size: 1.12rem; }
  .readout { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 12px; margin: 0 0 8px; color: var(--muted); font-weight: 500; }
  .readout b { color: var(--text); font-size: 2.2rem; line-height: 1.2; font-weight: 700; }
  .nav { display: flex; gap: 8px; }
  .nav button { display: grid; place-items: center; width: 44px; height: 44px; padding: 0; }
  .chart { border-radius: 8px; }
  svg { display: block; }
  .plot { touch-action: pan-y; cursor: grab; user-select: none; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .bar { fill: var(--primary); }
  .bar.now { fill: var(--now); }
  .bar.dim { opacity: 0.45; }
  .area { fill: var(--primary); opacity: 0.4; }
  .strip { margin-top: 0.4rem; touch-action: pan-y; cursor: pointer; }
  .strip .base { fill: var(--high); opacity: 0.6; }
  .window { fill: var(--primary); fill-opacity: 0.18; stroke: var(--primary); stroke-width: 2; }
</style>
