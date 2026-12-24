<script lang="ts">
  // Fitness chart (hand-made SVG): CTL and ATL lines and TSB bars on one load axis, daily load as
  // dots in a strip below (its own scale). The plan's projection continues them after today: dashed
  // lines, hollow dots. A cursor (today by default) shows the day's values in the readout above, which
  // doubles as the legend.
  // Six weeks by default (D-59). A drag or ‹ › moves through time, two fingers (or Ctrl and the wheel, or
  // + and −) zoom, a tap or the left and right keys move the cursor. The scales are those of the whole
  // series, so nothing jumps on the way.
  import type { Fitness } from "./analytics";
  import {
    clampWindow, dateTicks, datedLabel, daysIn, domain, homeWindow, linePath, linear, niceTicks, panWindow, signed, spanLabel,
    withProjection, zoomWindow, type FitWindow,
  } from "./dashboardView";
  import { innerHeight } from "svelte/reactivity/window";
  import Icon from "./Icon.svelte";
  import { scrubKey, stepIndex } from "./scrub";

  let { fitness: history, projection = [], view, onview }: {
    fitness: Fitness[];
    projection?: Fitness[];
    /** The days to show; null = six weeks around today. */
    view: FitWindow | null;
    onview: (w: FitWindow | null) => void;
  } = $props();

  const merged = $derived(withProjection(history, projection));
  const series = $derived(merged.series);
  /** Days up to today (solid); later ones are projected. */
  const na = $derived(merged.actual);
  const n = $derived(series.length);
  const home = $derived(homeWindow(na, n));
  const win = $derived(view ? clampWindow(view, n) : home);
  const atStart = $derived(win.end - win.length + 1 <= 0);
  const atEnd = $derived(win.end >= n - 1);
  const pannable = $derived(n > win.length);
  const pan = (by: number) => onview(panWindow(win, by, n));

  let width = $state(0);
  let svg = $state<SVGSVGElement>();
  /** Null = today, or the last day in view. */
  let cursor = $state<number | null>(null);

  /** Lower on a phone on its side, so the whole chart fits the screen. */
  const H = $derived((innerHeight.current ?? 900) < 500 ? 128 : 210);
  const STRIP = 52;
  const GAP = 14;
  const AXIS = 20;
  const ML = 36;
  const MR = 8;
  const MT = 8;
  const total = $derived(MT + H + GAP + STRIP + AXIS);
  const uid = $props.id();

  const inView = $derived(daysIn(win));
  /** The days drawn: one more on each side, so the lines run off the edges. */
  const from = $derived(Math.max(0, inView[0] - 1));
  const drawn = $derived(series.slice(from, inView[1] + 2));
  const idx = $derived.by(() => {
    const [a, b] = inView;
    if (cursor != null && cursor >= a && cursor <= b) return cursor;
    return Math.max(a, Math.min(b, na - 1));
  });
  const projected = $derived(idx >= na);
  const at = $derived(n ? series[idx] : null);
  const x = $derived(linear(win.end - win.length + 1, win.end, ML, Math.max(ML + 1, width - MR)));
  const yDom = $derived(domain(series.flatMap((f) => [f.ctl, f.atl, f.tsb])));
  const y = $derived(linear(yDom[0], yDom[1], MT + H, MT));
  const yTicks = $derived(niceTicks(yDom[0], yDom[1], 4).filter((t) => t >= yDom[0] && t <= yDom[1]));
  const loadMax = $derived(series.reduce((m, f) => Math.max(m, f.load), 1));
  const yLoad = $derived(linear(0, loadMax, MT + H + GAP + STRIP, MT + H + GAP + 4));
  const xTicks = $derived(dateTicks(drawn.map((f) => f.date), Math.max(2, Math.floor(width / 90)))
    .map((t) => ({ ...t, x: x(from + t.index) })).filter((t) => t.x >= ML && t.x <= width - MR));
  const barW = $derived(Math.max(1, Math.min(24, ((width - ML - MR) / Math.max(1, win.length)) * 0.7)));

  // One path per kind of mark, however many days are in view.
  const line = (k: "ctl" | "atl", ahead: boolean) =>
    linePath(drawn.map((f, i) => ((ahead ? from + i >= na - 1 : from + i < na) ? f[k] : null)), (i) => x(from + i), y);
  const bars = (neg: boolean, ahead: boolean) =>
    drawn.map((f, i) => (from + i >= na === ahead && f.tsb !== 0 && f.tsb < 0 === neg ? `M${x(from + i).toFixed(1)},${y(0).toFixed(1)}V${y(f.tsb).toFixed(1)}` : "")).join("");
  const dots = (ahead: boolean) => {
    const r = win.length > 120 ? 2 : 3.5;
    return drawn.map((f, i) => (from + i >= na === ahead && f.load > 0
      ? `M${(x(from + i) - r).toFixed(1)},${yLoad(f.load).toFixed(1)}a${r},${r} 0 1 0 ${2 * r},0a${r},${r} 0 1 0 ${-2 * r},0` : "")).join("");
  };

  // One finger drags, two zoom around the day between them and drag too; a press without moving is a tap.
  const fingers = new Map<number, number>();
  let start: { win: FitWindow; mid: number; gap: number } | null = null;
  let moved = false;
  const middle = () => [...fingers.values()].reduce((a, b) => a + b, 0) / Math.max(1, fingers.size);
  const spread = () => {
    const [a, b] = fingers.values();
    return b == null ? 0 : Math.max(24, Math.abs(a - b));
  };
  const plot = () => Math.max(1, width - ML - MR);
  const px = (e: MouseEvent) => e.clientX - (svg?.getBoundingClientRect().left ?? 0);
  const grab = () => (start = fingers.size ? { win, mid: middle(), gap: spread() } : null);
  const frac = (p: number) => Math.min(1, Math.max(0, (p - ML) / plot()));

  function down(e: PointerEvent) {
    if (!fingers.size) moved = false;
    fingers.set(e.pointerId, px(e));
    svg?.setPointerCapture(e.pointerId);
    grab();
  }
  function move(e: PointerEvent) {
    if (!fingers.has(e.pointerId)) {
      if (e.pointerType === "mouse") point(px(e));
      return;
    }
    fingers.set(e.pointerId, px(e));
    if (!start) return;
    const dx = middle() - start.mid;
    if (Math.abs(dx) > 6 || fingers.size > 1) moved = true;
    if (!moved) return;
    let w = start.win;
    if (start.gap) w = zoomWindow(w, start.gap / spread(), frac(start.mid), n);
    onview(panWindow(w, (-dx / plot()) * w.length, n));
  }
  function up(e: PointerEvent, cancelled = false) {
    if (!fingers.delete(e.pointerId)) return;
    if (!moved && !cancelled && !fingers.size) point(px(e));
    // the finger left goes on from here
    grab();
  }
  function point(p: number) {
    const [a, b] = inView;
    cursor = Math.min(b, Math.max(a, Math.round(win.end - win.length + 1 + frac(p) * (win.length - 1))));
  }

  // Not passive: two fingers are ours, else the page would scroll and take the gesture over.
  $effect(() => {
    const el = svg;
    if (!el) return;
    const hold = (e: TouchEvent) => e.touches.length > 1 && e.cancelable && e.preventDefault();
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      onview(zoomWindow(win, Math.exp(e.deltaY * 0.004), frac(px(e)), n));
    };
    el.addEventListener("touchstart", hold, { passive: false });
    el.addEventListener("touchmove", hold, { passive: false });
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      el.removeEventListener("touchstart", hold);
      el.removeEventListener("touchmove", hold);
      el.removeEventListener("wheel", wheel);
    };
  });

  const arrows = scrubKey((dir) => {
    const next = stepIndex(idx, dir * (win.length > 120 ? 7 : 1), n);
    if (next === idx) return false;
    if (next < inView[0]) pan(next - inView[0]);
    else if (next > inView[1]) pan(next - inView[1]);
    cursor = next;
    return true;
  });
  function onKey(e: KeyboardEvent) {
    const zoom = e.key === "+" || e.key === "=" ? 1 / 1.4 : e.key === "-" ? 1.4 : 0;
    if (!zoom || e.ctrlKey || e.metaKey) return arrows(e);
    e.preventDefault();
    onview(zoomWindow(win, zoom, frac(x(idx)), n));
  }
</script>

<div class="top">
{#if n}
  <div class="span">
    {#if pannable}<button class="arrow" aria-label="Earlier" disabled={atStart} onclick={() => pan(-win.length / 2)}><Icon name="left" size={20} /></button>{/if}
    <span>{spanLabel(series[inView[0]].date, series[inView[1]].date)}</span>
    {#if pannable}<button class="arrow" aria-label="Later" disabled={atEnd} onclick={() => pan(win.length / 2)}><Icon name="chevron" size={20} /></button>{/if}
    {#if view}<button class="back" onclick={() => { cursor = null; onview(null); }}>Today</button>{/if}
  </div>
{/if}
<div class="readout" aria-live="polite">
  {#if at}
    <span class="date">{datedLabel(at.date, history[history.length - 1].date)}{#if projected} <small class="plan">planned</small>{/if}</span>
    <span class="kv"><i class="key line ctl"></i><b>{Math.round(at.ctl)}</b> Fitness</span>
    <span class="kv"><i class="key line atl"></i><b>{Math.round(at.atl)}</b> Fatigue</span>
    <span class="kv"><i class="key bar" class:neg={at.tsb < 0}></i><b>{signed(at.tsb)}</b> Form</span>
    <span class="kv"><i class="key dot" class:hollow={projected}></i><b>{Math.round(at.load)}</b> {projected ? "Planned load" : "Load"}</span>
    {#if n > na}<span class="kv plan-key"><i class="key line ctl dash"></i>Plan projection</span>{/if}
  {/if}
</div>
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="chart"
  bind:clientWidth={width}
  tabindex="0"
  onkeydown={onKey}
  role="group"
  aria-label="Fitness chart. Left and right move the day, plus and minus zoom."
>
  {#if width && n}
    <svg
      bind:this={svg}
      {width} height={total} role="presentation" class:pannable
      onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={(e) => up(e, true)}
    >
      <clipPath id="{uid}-plot"><rect x={ML} y="0" width={plot()} height={total} /></clipPath>
      <rect {width} height={total} fill="transparent" />
      {#each yTicks as t (t)}
        <line class="grid" class:zero={t === 0} x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
      {/each}
      <!-- daily load strip -->
      <line class="grid" x1={ML} x2={width - MR} y1={yLoad(0)} y2={yLoad(0)} />
      <text class="tick" x={ML - 6} y={yLoad(loadMax) + 4} text-anchor="end">{Math.round(loadMax)}</text>
      <text class="tick" x={ML - 6} y={yLoad(0)} text-anchor="end">0</text>
      <g clip-path="url(#{uid}-plot)">
        {#each [false, true] as ahead (ahead)}
          <path class="tsb" class:proj={ahead} d={bars(false, ahead)} stroke-width={barW} />
          <path class="tsb neg" class:proj={ahead} d={bars(true, ahead)} stroke-width={barW} />
        {/each}
        {#if inView[1] >= na}
          <line class="today" x1={x(na - 1)} x2={x(na - 1)} y1={MT} y2={MT + H + GAP + STRIP} />
          <path class="line atl proj" d={line("atl", true)} />
          <path class="line ctl proj" d={line("ctl", true)} />
        {/if}
        <path class="line atl" d={line("atl", false)} />
        <path class="line ctl" d={line("ctl", false)} />
        <path class="load" d={dots(false)} />
        <path class="load proj" d={dots(true)} />
      </g>
      {#each xTicks as t (t.index + from)}
        <text class="tick" x={t.x} y={total - 4} text-anchor="middle">{t.label}</text>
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
  .span .back { width: auto; margin-left: auto; padding: 0 16px; color: var(--primary); font-weight: 600; }
  /* Fingers drag; and the rows above the chart stay put while they do. */
  @media (pointer: coarse) { .span .arrow { display: none; } }
  @media (max-width: 600px) {
    .span { white-space: nowrap; }
    .readout { display: grid; grid-template-columns: 1fr 1fr; }
    .readout .date { grid-column: 1 / -1; }
    .plan-key { display: none; }
  }
  @media (orientation: landscape) and (max-height: 499px) {
    .top { display: flex; flex-direction: row-reverse; justify-content: space-between; gap: 12px; }
    .span > span, .plan-key { display: none; }
    .readout { gap: 0.3rem 0.9rem; }
  }
  .grid { stroke: var(--line); stroke-width: 1; }
  .grid.zero { stroke: var(--muted); opacity: 0.45; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .tsb { stroke: var(--pos); opacity: 0.55; }
  .tsb.neg { stroke: color-mix(in srgb, var(--primary) 60%, var(--highest)); }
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
