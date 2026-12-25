<script lang="ts">
  // Weekly load columns (ISO weeks, Monday start), twelve at a time: a drag, ‹ › or a sideways scroll
  // goes back through the history. The selected week (the last one in view by default) shows its load,
  // time, distance and count in the readout. Focus the chart and use left/right to change week; hover
  // or tap a column. With a plan, each week's planned TSS is a
  // wide pale column and the ridden load a narrower one in front: a pale top is what was missed, a
  // bar standing out above it what was ridden on top.
  import type { PlannedWeekTss, WeekSummary } from "./analytics";
  import { hoursLabel, linear, niceTicks, shortDate } from "./dashboardView";
  import { distance, distanceUnit, type Units } from "./settings";
  import Icon from "./Icon.svelte";
  import { barWindow, panZoom } from "./panZoom";
  import { scrubKey, stepIndex } from "./scrub";

  let { weeks: all, units, tssGoal = null, planned = [] }: {
    weeks: WeekSummary[]; units: Units; tssGoal?: number | null; planned?: PlannedWeekTss[];
  } = $props();

  const plannedOf = $derived(new Map(planned.map((p) => [p.start, p.tss])));

  let width = $state(0);
  /** The selected week, in `all`; null = the last one in view. */
  let cursor = $state<number | null>(null);
  /** The last week in view; null = the current one. */
  let wantedEnd = $state<number | null>(null);

  const H = 150;
  const MT = 14;
  const ML = 36;
  const MR = 8;
  const AXIS = 20;

  const VISIBLE = 12;
  const win = $derived(barWindow(wantedEnd, VISIBLE, all.length));
  const from = $derived(win.end - win.length + 1);
  const weeks = $derived(all.slice(from, win.end + 1));
  const n = $derived(weeks.length);
  const idx = $derived(cursor == null || cursor < from || cursor > win.end ? n - 1 : cursor - from);
  const current = $derived(from + idx === all.length - 1);
  const move = (end: number) => (wantedEnd = barWindow(end, VISIBLE, all.length).end);
  const at = $derived(n ? weeks[idx] : null);
  const top = $derived(Math.max(10, tssGoal ?? 0, ...weeks.map((w) => w.load), ...weeks.map((w) => plannedOf.get(w.start) ?? 0)) * 1.08);
  const atPlanned = $derived(at ? plannedOf.get(at.start) ?? null : null);
  const y = $derived(linear(0, top, MT + H, MT));
  const ticks = $derived(niceTicks(0, top, 3).filter((t) => t <= top));
  const slot = $derived((width - ML - MR) / Math.max(1, n));
  const planW = $derived(Math.max(3, Math.min(34, slot - 4)));
  const barW = $derived(Math.max(2, Math.round(planW * 0.55)));
  const cx = (i: number) => ML + slot * (i + 0.5);

  /** A column with rounded ends. */
  function column(i: number, v: number, w: number): string {
    const x0 = cx(i) - w / 2;
    const yb = y(0);
    const yt = Math.min(yb - 1, y(v));
    const r = Math.min(6, w / 2, (yb - yt) / 2);
    const x1 = x0 + w;
    return `M${x0 + r},${yb}Q${x0},${yb} ${x0},${yb - r}V${yt + r}Q${x0},${yt} ${x0 + r},${yt}H${x1 - r}Q${x1},${yt} ${x1},${yt + r}V${yb - r}Q${x1},${yb} ${x1 - r},${yb}Z`;
  }

  function point(px: number) {
    const i = Math.floor((px - ML) / slot);
    if (i >= 0 && i < n) cursor = from + i;
  }

  const onKey = scrubKey((dir) => {
    const at = from + idx;
    const next = stepIndex(at, dir, all.length);
    if (next === at) return false;
    cursor = next;
    if (next < from) move(next + VISIBLE - 1);
    else if (next > win.end) move(next);
    return true;
  });
</script>

<div class="top">
<div aria-live="polite">
  {#if at}
    <p class="hero"><b>{Math.round(at.load)}</b><span>{atPlanned != null ? `of ${Math.round(atPlanned)} ` : ""}TSS</span></p>
    <p class="muted">{current ? "This week" : `Week of ${shortDate(at.start)}${at.start.slice(0, 4) === all[all.length - 1].start.slice(0, 4) ? "" : ` ${at.start.slice(0, 4)}`}`}: {hoursLabel(at.movingS / 3600)}, {distance(at.distanceM, units)} {distanceUnit(units)}, {at.activities} {at.activities === 1 ? "activity" : "activities"}</p>
  {/if}
</div>
{#if all.length > VISIBLE}
  <div class="nav">
    <button aria-label="Earlier weeks" disabled={from === 0} onclick={() => move(win.end - VISIBLE)}><Icon name="left" size={20} /></button>
    <button aria-label="Later weeks" disabled={win.end === all.length - 1} onclick={() => move(win.end + VISIBLE)}><Icon name="chevron" size={20} /></button>
  </div>
{/if}
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:clientWidth={width} tabindex="0" onkeydown={onKey} role="group" aria-label="Weekly load. Left and right change the week.">
  {#if width}
    <svg {width} height={MT + H + AXIS} role="presentation" class:pannable={all.length > VISIBLE}
      {@attach panZoom({ view: () => ({ win, total: all.length }), plot: () => ({ left: ML, width: width - ML - MR }), onview: (w) => move(w.end), onpoint: point, snap: true })}>
      <rect {width} height={MT + H + AXIS} fill="transparent" />
      {#each ticks as t (t)}
        <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
      {/each}
      {#each weeks as w, i (w.start)}
        {#if plannedOf.get(w.start)}<path class="planned" d={column(i, plannedOf.get(w.start) ?? 0, planW)} />{/if}
        {#if w.load > 0}<path class="bar" class:on={i === idx} d={column(i, w.load, barW)} />{/if}
        {#if i % Math.ceil(52 / Math.max(1, slot)) === (n - 1) % Math.ceil(52 / Math.max(1, slot))}
          <text class="tick" x={cx(i)} y={MT + H + AXIS - 4} text-anchor="middle">{shortDate(w.start)}</text>
        {/if}
      {/each}
      {#if tssGoal}
        <line class="goal" x1={ML} x2={width - MR} y1={y(tssGoal)} y2={y(tssGoal)} />
        <text class="tick goal-label" x={width - MR} y={y(tssGoal) - 4} text-anchor="end">goal {Math.round(tssGoal)}</text>
      {/if}
    </svg>
  {/if}
</div>

<style>
  p { margin: 0; font-size: 0.94rem; }
  .top { position: relative; }
  .nav { position: absolute; top: 0; right: 0; display: flex; gap: 8px; }
  .nav button { display: grid; place-items: center; width: 44px; height: 44px; padding: 0; }
  /* Fingers drag. */
  @media (pointer: coarse) { .nav { display: none; } }
  .pannable { cursor: grab; user-select: none; }
  .hero { display: flex; align-items: baseline; gap: 10px; color: var(--muted); font-size: 1.06rem; font-weight: 600; }
  .hero b { font-size: 2.5rem; line-height: 1.1; font-weight: 800; letter-spacing: -0.02em; color: var(--text); }
  .chart { margin-top: 0.4rem; border-radius: 8px; touch-action: pan-y; }
  svg { display: block; overflow: visible; }
  .grid { stroke: var(--line); stroke-width: 1; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .bar { fill: var(--primary); }
  .bar.on { fill: var(--now); }
  .planned { fill: color-mix(in srgb, var(--outline) 42%, var(--low)); }
  .goal { stroke: var(--muted); stroke-width: 1; }
  .goal-label { font-size: 10px; }
</style>
