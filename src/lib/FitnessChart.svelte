<script lang="ts">
  // Fitness chart (hand-made SVG): CTL and ATL lines and TSB bars on one load axis, daily load as
  // dots in a strip below (its own scale). A cursor (last day by default) shows the day's values in
  // the readout above, which doubles as the legend. Focus the chart and use left/right to
  // move the cursor; hover or drag with a pointer. With a plan the projection continues
  // the lines dashed after today (planned load as hollow dots); the cursor starts on today.
  // With more history than the window shows (D-59), a drag or ‹ › moves the window instead, and a
  // tap moves the cursor.
  import type { Fitness } from "./analytics";
  import { clampWindow, dateTicks, domain, linePath, linear, datedLabel, nearestIndex, niceTicks, panWindow, signed, sliceWindow, spanLabel, withProjection, type FitWindow } from "./dashboardView";
  import { innerHeight } from "svelte/reactivity/window";
  import Icon from "./Icon.svelte";
  import { scrubKey, stepIndex } from "./scrub";

  let { fitness: history, projection = [], view, onview }: {
    /** The whole series; `view` says which days to draw. */
    fitness: Fitness[];
    projection?: Fitness[];
    view: FitWindow;
    onview: (w: FitWindow) => void;
  } = $props();

  const days = $derived(history.length);
  const win = $derived(clampWindow(view, days));
  const visible = $derived(sliceWindow(history, view));
  const atStart = $derived(win.end - win.length < 0);
  const atEnd = $derived(win.end >= days - 1);
  const pannable = $derived(days > win.length);
  const pan = (by: number) => onview(panWindow(view, by, days));
  const half = $derived(Math.max(1, Math.round(win.length / 2)));

  const merged = $derived(withProjection(visible, atEnd ? projection : []));
  const fitness = $derived(merged.series);
  /** Entries up to today (solid); later ones are projected. */
  const na = $derived(merged.actual);

  let width = $state(0);
  let el = $state<HTMLElement>();
  let cursor = $state<number | null>(null);
  // A new range (or a refresh) puts the cursor back on the last day.
  $effect(() => {
    void merged;
    cursor = null;
  });

  /** Lower on a phone on its side, so the whole chart fits the screen. */
  const H = $derived((innerHeight.current ?? 900) < 500 ? 128 : 210);
  const STRIP = 46;
  const GAP = 14;
  const AXIS = 20;
  const ML = 36;
  const MR = 8;
  const MT = 8;
  const total = $derived(MT + H + GAP + STRIP + AXIS);

  const n = $derived(fitness.length);
  const idx = $derived(cursor == null || cursor >= n ? Math.max(0, (na || n) - 1) : cursor);
  const projected = $derived(idx >= na);
  const at = $derived(n ? fitness[idx] : null);
  const x = $derived(linear(0, Math.max(1, n - 1), ML, Math.max(ML + 1, width - MR)));
  const yDom = $derived(domain(fitness.flatMap((f) => [f.ctl, f.atl, f.tsb])));
  const y = $derived(linear(yDom[0], yDom[1], MT + H, MT));
  const yTicks = $derived(niceTicks(yDom[0], yDom[1], 4).filter((t) => t >= yDom[0] && t <= yDom[1]));
  const loadMax = $derived(Math.max(1, ...fitness.map((f) => f.load)));
  const yLoad = $derived(linear(0, loadMax, MT + H + GAP + STRIP, MT + H + GAP + 4));
  const xTicks = $derived(dateTicks(fitness.map((f) => f.date), Math.max(2, Math.floor(width / 90))));
  const barW = $derived(Math.max(1, Math.min(24, ((width - ML - MR) / Math.max(1, n)) * 0.7)));
  const solid = (k: "ctl" | "atl") => fitness.map((f, i) => (i < na ? f[k] : null));
  const dashed = (k: "ctl" | "atl") => fitness.map((f, i) => (i >= na - 1 ? f[k] : null));
  const ctlPath = $derived(width ? linePath(solid("ctl"), x, y) : "");
  const atlPath = $derived(width ? linePath(solid("atl"), x, y) : "");
  const ctlProj = $derived(width && n > na ? linePath(dashed("ctl"), x, y) : "");
  const atlProj = $derived(width && n > na ? linePath(dashed("atl"), x, y) : "");
  const step = $derived(n > 120 ? 7 : 1);

  function point(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    cursor = nearestIndex(n, e.clientX - r.left, ML, width - MR);
  }

  /** A press on a chart that can pan: from where, and the pixels per day then. */
  let drag: { x: number; from: FitWindow; perDay: number; moved: boolean } | null = null;
  function down(e: PointerEvent) {
    if (!pannable) return point(e);
    drag = { x: e.clientX, from: win, perDay: Math.max(0.1, (width - ML - MR) / Math.max(1, n - 1)), moved: false };
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (!drag) return point(e);
    const dx = e.clientX - drag.x;
    if (Math.abs(dx) > 6) drag.moved = true;
    if (drag.moved) onview(panWindow(drag.from, -Math.round(dx / drag.perDay), days));
  }
  function up(e: PointerEvent) {
    if (drag && !drag.moved) point(e);
    drag = null;
  }

  const onKey = scrubKey((dir) => {
    const next = stepIndex(idx, dir * step, n);
    if (next === idx) return false;
    cursor = next;
    return true;
  });
</script>

<div class="top">
{#if visible.length}
  <div class="span">
    {#if pannable}<button aria-label="Earlier" disabled={atStart} onclick={() => pan(-half)}><Icon name="left" size={20} /></button>{/if}
    <span>{spanLabel(visible[0].date, visible[visible.length - 1].date)}</span>
    {#if pannable}<button aria-label="Later" disabled={atEnd} onclick={() => pan(half)}><Icon name="chevron" size={20} /></button>{/if}
  </div>
{/if}
<div class="readout" aria-live="polite">
  {#if at}
    <span class="date">{datedLabel(at.date, history[history.length - 1].date)}{#if projected} <small class="plan">planned</small>{/if}</span>
    <span class="kv"><i class="key line ctl"></i><b>{Math.round(at.ctl)}</b> Fitness</span>
    <span class="kv"><i class="key line atl"></i><b>{Math.round(at.atl)}</b> Fatigue</span>
    <span class="kv"><i class="key bar" class:neg={at.tsb < 0}></i><b>{signed(at.tsb)}</b> Form</span>
    <span class="kv"><i class="key dot" class:hollow={projected}></i><b>{Math.round(at.load)}</b> {projected ? "Planned load" : "Load"}</span>
    {#if n > na && !projected}<span class="kv plan-key"><i class="key line ctl dash"></i>Plan projection</span>{/if}
  {/if}
</div>
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="chart"
  bind:this={el}
  bind:clientWidth={width}
  tabindex="0"
  onkeydown={onKey}
  role="group"
  aria-label="Fitness chart. Left and right move the day."
>
  {#if width}
    <svg
      {width} height={total} role="presentation" class:pannable
      onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={() => (drag = null)}
    >
      {#each yTicks as t (t)}
        <line class="grid" class:zero={t === 0} x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
      {/each}
      {#each fitness as f, i (f.date)}
        {#if f.tsb !== 0}
          <rect
            class="tsb" class:neg={f.tsb < 0} class:proj={i >= na}
            x={x(i) - barW / 2} width={barW}
            y={Math.min(y(f.tsb), y(0))} height={Math.max(0.5, Math.abs(y(f.tsb) - y(0)))}
            rx={barW >= 6 ? 2 : 0}
          />
        {/if}
      {/each}
      {#if n > na}
        <line class="today" x1={x(na - 1)} x2={x(na - 1)} y1={MT} y2={MT + H + GAP + STRIP} />
        <path class="line atl proj" d={atlProj} />
        <path class="line ctl proj" d={ctlProj} />
      {/if}
      <path class="line atl" d={atlPath} />
      <path class="line ctl" d={ctlPath} />
      <!-- daily load strip -->
      <line class="grid" x1={ML} x2={width - MR} y1={yLoad(0)} y2={yLoad(0)} />
      <text class="tick" x={ML - 6} y={yLoad(loadMax) + 4} text-anchor="end">{Math.round(loadMax)}</text>
      <text class="tick" x={ML - 6} y={yLoad(0)} text-anchor="end">0</text>
      {#each fitness as f, i (f.date)}
        {#if f.load > 0}<circle class="load" class:proj={i >= na} cx={x(i)} cy={yLoad(f.load)} r={n > 120 ? 2.5 : 3.5} />{/if}
      {/each}
      {#each xTicks as t (t.index)}
        <text class="tick" x={x(t.index)} y={total - 4} text-anchor="middle">{t.label}</text>
      {/each}
      {#if at}
        <line class="cursor" x1={x(idx)} x2={x(idx)} y1={MT} y2={MT + H + GAP + STRIP} />
        <circle class="mark ctl" cx={x(idx)} cy={y(at.ctl)} r="4.5" />
        <circle class="mark atl" cx={x(idx)} cy={y(at.atl)} r="4.5" />
      {/if}
    </svg>
  {/if}
</div>

<style>
  .readout { display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; align-items: center; font-size: 0.94rem; color: var(--muted); min-height: 1.4rem; }
  .readout .date { color: var(--text); font-weight: 600; min-width: 7rem; }
  .kv { display: inline-flex; align-items: center; gap: 0.35rem; }
  .kv b { color: var(--text); font-variant-numeric: tabular-nums; font-size: 0.95rem; }
  .key { display: inline-block; flex: none; }
  .key.line { width: 14px; height: 2px; border-radius: 1px; }
  .key.ctl { background: var(--primary); }
  .key.atl { background: var(--series-2); }
  .key.bar { width: 8px; height: 10px; border-radius: 2px; background: var(--pos); opacity: 0.7; }
  .key.bar.neg { background: color-mix(in srgb, var(--primary) 60%, var(--highest)); }
  .key.dot { width: 7px; height: 7px; border-radius: 50%; background: var(--muted); }
  .key.dot.hollow { background: none; box-shadow: inset 0 0 0 1.5px var(--muted); }
  .key.line.dash { background: repeating-linear-gradient(90deg, var(--primary) 0 4px, transparent 4px 7px); }
  .plan { color: var(--primary); font-weight: 500; margin-left: 0.25rem; }
  .chart { margin-top: 0.4rem; border-radius: 8px; touch-action: pan-y; }
  svg { display: block; overflow: visible; }
  svg.pannable { cursor: grab; user-select: none; }
  .span { display: flex; align-items: center; gap: 0.6rem; min-height: 44px; font-size: 0.9rem; color: var(--muted); font-variant-numeric: tabular-nums; }
  .span button { display: grid; place-items: center; width: 44px; height: 44px; padding: 0; }
  @media (orientation: landscape) and (max-height: 499px) {
    .top { display: flex; flex-direction: row-reverse; justify-content: space-between; gap: 12px; }
    .span > span, .plan-key { display: none; }
    .readout { gap: 0.3rem 0.9rem; }
  }
  .grid { stroke: var(--line); stroke-width: 1; }
  .grid.zero { stroke: var(--muted); opacity: 0.45; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .tsb { fill: var(--pos); opacity: 0.55; }
  .tsb.neg { fill: color-mix(in srgb, var(--primary) 60%, var(--highest)); }
  .line { fill: none; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .line.ctl { stroke: var(--primary); stroke-width: 4; }
  .line.atl { stroke: var(--series-2); }
  .load { fill: var(--muted); opacity: 0.8; }
  .load.proj { fill: none; stroke: var(--muted); stroke-width: 1.5; }
  .tsb.proj { opacity: 0.22; }
  .line.proj { stroke-dasharray: 5 5; opacity: 0.85; }
  .today { stroke: var(--muted); stroke-width: 1; stroke-dasharray: 2 4; opacity: 0.6; }
  .cursor { stroke: var(--now); stroke-width: 2; opacity: 0.6; }
  .mark { stroke: var(--low); stroke-width: 2; }
  .mark.ctl { fill: var(--primary); }
  .mark.atl { fill: var(--series-2); }
</style>
