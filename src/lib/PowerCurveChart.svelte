<script lang="ts">
  // Power curve (mean-max power per duration), log time axis: all-time and the last 90 days,
  // with the CP model as a reference line. The cursor steps through the durations; the readout
  // gives the watts and the date of each effort. Focus + left/right, or hover / drag.
  import type { CpModel, CurvePoint } from "./analytics";
  import { curveTickLabel, curveTicks, dateOfMs, durationLabel, linear, logScale, nearestOf, niceTicks } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";

  let { curve, curve90, cp }: { curve: CurvePoint[]; curve90: CurvePoint[]; cp: CpModel | null } = $props();

  let width = $state(0);
  let el = $state<HTMLElement>();
  let cursor = $state<number | null>(null);

  const H = 200;
  const MT = 10;
  const ML = 40;
  const MR = 10;
  const AXIS = 20;

  const durations = $derived([...new Set([...curve, ...curve90].map((p) => p.durationS))].sort((a, b) => a - b));
  const n = $derived(durations.length);
  /** Default cursor: 5 min (or the closest duration). */
  const idx = $derived(cursor != null && cursor < n ? cursor : n ? nearestOf(durations, 300) : 0);
  const dur = $derived(durations[idx]);
  const all = $derived(curve.find((p) => p.durationS === dur) ?? null);
  const recent = $derived(curve90.find((p) => p.durationS === dur) ?? null);
  const x = $derived(logScale(Math.min(1, durations[0] ?? 1), Math.max(60, durations[n - 1] ?? 60), ML, Math.max(ML + 1, width - MR)));
  const top = $derived(Math.max(100, ...curve.map((p) => p.watts), ...curve90.map((p) => p.watts)) * 1.08);
  const y = $derived(linear(0, top, MT + H, MT));
  const yTicks = $derived(niceTicks(0, top, 4).filter((t) => t <= top));
  const xTicks = $derived(curveTicks(durations[n - 1] ?? 60));
  const path = (pts: CurvePoint[]) => pts.map((p, i) => `${i ? "L" : "M"}${x(p.durationS).toFixed(1)},${y(p.watts).toFixed(1)}`).join("");

  function onPointer(e: PointerEvent) {
    if (!n) return;
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    const px = e.clientX - r.left;
    cursor = nearestOf(durations.map((d) => x(d)), px);
  }

  const onKey = scrubKey((dir) => {
    const next = stepIndex(idx, dir, n);
    if (next === idx) return false;
    cursor = next;
    return true;
  });
</script>

<div class="readout" aria-live="polite">
  {#if dur != null}
    <span class="date">{durationLabel(dur)}</span>
    <span class="kv"><i class="key all"></i>{#if all}<b>{Math.round(all.watts)} W</b> best ever, {dateOfMs(all.startTime)}{:else}— best ever{/if}</span>
    <span class="kv"><i class="key recent"></i>{#if recent}<b>{Math.round(recent.watts)} W</b> in 90 days, {dateOfMs(recent.startTime)}{:else}— in 90 days{/if}</span>
  {/if}
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:this={el} bind:clientWidth={width} tabindex="0" onkeydown={onKey} role="group" aria-label="Power curve. Left and right change the duration.">
  {#if width}
    <svg {width} height={MT + H + AXIS} role="presentation" onpointermove={onPointer} onpointerdown={onPointer}>
      {#each yTicks as t (t)}
        <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
      {/each}
      {#each xTicks as t (t)}
        <line class="grid v" x1={x(t)} x2={x(t)} y1={MT} y2={MT + H} />
        <text class="tick" x={x(t)} y={MT + H + AXIS - 4} text-anchor="middle">{curveTickLabel(t)}</text>
      {/each}
      {#if cp}
        <line class="cp" x1={ML} x2={width - MR} y1={y(cp.cpW)} y2={y(cp.cpW)} />
        <text class="tick" x={width - MR} y={y(cp.cpW) - 5} text-anchor="end">CP {Math.round(cp.cpW)} W</text>
      {/if}
      <path class="line all" d={path(curve)} />
      <path class="line recent" d={path(curve90)} />
      {#if dur != null}
        <line class="cursor" x1={x(dur)} x2={x(dur)} y1={MT} y2={MT + H} />
        {#if all}<circle class="mark all" cx={x(dur)} cy={y(all.watts)} r="4.5" />{/if}
        {#if recent}<circle class="mark recent" cx={x(dur)} cy={y(recent.watts)} r="4.5" />{/if}
      {/if}
    </svg>
  {/if}
</div>

<style>
  .readout { display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; align-items: center; font-size: 0.85rem; color: var(--muted); min-height: 1.4rem; }
  .readout .date { color: var(--text); font-weight: 600; min-width: 4.5rem; }
  .kv { display: inline-flex; align-items: center; gap: 0.35rem; }
  .kv b { color: var(--text); font-variant-numeric: tabular-nums; font-size: 0.95rem; }
  .key { display: inline-block; width: 14px; height: 2px; border-radius: 1px; flex: none; }
  .key.all { background: var(--primary); }
  .key.recent { background: var(--series-2); }
  .chart { margin-top: 0.4rem; border-radius: 8px; touch-action: pan-y; }
  svg { display: block; overflow: visible; }
  .grid { stroke: var(--line); stroke-width: 1; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .cp { stroke: var(--muted); stroke-width: 1; opacity: 0.7; }
  .line { fill: none; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .line.all { stroke: var(--primary); stroke-width: 4; }
  .line.recent { stroke: var(--series-2); }
  .cursor { stroke: var(--now); stroke-width: 2; opacity: 0.6; }
  .mark { stroke: var(--low); stroke-width: 2; }
  .mark.all { fill: var(--primary); }
  .mark.recent { fill: var(--series-2); }
</style>
