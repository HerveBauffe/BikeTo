<script lang="ts">
  // Ride chart for the activity detail: power and heart rate as stacked panels that
  // share the time axis (one y-scale each: no dual axis). Power jumps from second to second, so
  // its line is an average over some seconds, with the recorded power faint behind it. The colour
  // under it is the power zone: the planned steps when there are some, else the zone ridden. A shared
  // cursor shows the values at that time: hover, tap or drag; focus + left/right moves it (big steps).
  // Two fingers (or Ctrl and the wheel, or + and −) zoom in; then a drag or a sideways scroll moves
  // through the ride. The scales stay those of the whole ride.
  import type { ActivityAnalysis } from "./analytics";
  import { clock } from "./format";
  import { bucketMeans, clampWindow, hasValues, linePath, linear, niceTicks, panWindow, rolling, smoothingS, zoomWindow, type FitWindow } from "./dashboardView";
  import Icon from "./Icon.svelte";
  import { panZoom } from "./panZoom";
  import { scrubKey, stepIndex } from "./scrub";
  import { ZONES, zoneIndex } from "./chart";
  import type { TargetPiece } from "./workoutFit";

  // `targets`: the planned workout as zone-colored blocks behind the power line (activity seconds).
  let { data, ftpW = null, targets = [], outdoor = false }: { data: ActivityAnalysis; ftpW?: number | null; targets?: TargetPiece[]; outdoor?: boolean } = $props();

  let width = $state(0);
  /** The second the cursor is on; null = the middle of what is shown. */
  let cursor = $state<number | null>(null);
  /** The seconds shown; null = the whole ride. */
  let view = $state.raw<FitWindow | null>(null);
  /** No closer than two minutes. */
  const MIN_S = 120;

  const ML = 40;
  const MR = 10;
  const GAP = 30; // room for the next panel's name
  const TOP = 24;
  const AXIS = 20;

  const len = $derived(Math.max(data.power.length, data.hr.length));
  // Another ride: all of it.
  $effect(() => {
    void data;
    view = cursor = null;
  });
  const win = $derived(clampWindow(view ?? { end: len - 1, length: len }, len, MIN_S));
  const zoomed = $derived(win.length < len);
  const t0 = $derived(win.end - win.length + 1);
  const plot = $derived(Math.max(1, width - ML - MR));
  /** Seconds in one point of the lines, about 2 px, and the first and last points in view. */
  const secPer = $derived(Math.max(1, Math.ceil(win.length / Math.max(2, plot / 2))));
  const from = $derived(Math.max(0, Math.floor(t0 / secPer) - 1));
  const to = $derived(Math.min(Math.ceil(len / secPer), Math.floor(win.end / secPer) + 2));
  const avgS = $derived(smoothingS(win.length, plot, outdoor));
  const averaged = $derived(hasValues(data.power) ? rolling(data.power, avgS) : null);
  const recorded = $derived(averaged && bucketMeans(data.power, secPer, from, to));
  const power = $derived(averaged && bucketMeans(averaged, secPer, from, to));
  const hr = $derived(hasValues(data.hr) ? bucketMeans(data.hr, secPer, from, to) : null);
  const n = $derived(to - from);
  /** A second of the ride, and a point of the lines. */
  const xt = $derived(linear(t0, Math.max(t0 + 1, win.end), ML, ML + plot));
  const x = $derived((i: number) => xt((from + i + 0.5) * secPer));

  interface Panel { key: string; label: string; note?: string; unit: string; values: (number | null)[]; h: number; lo: number; hi: number; ref?: { v: number; label: string } }
  const max = (s: (number | null)[]) => s.reduce<number>((m, v) => Math.max(m, v ?? 0), 0);
  const min = (s: (number | null)[]) => s.reduce<number>((m, v) => Math.min(m, v ?? m), Infinity);
  const topPower = $derived(averaged ? max(averaged) : 0);
  const hrRange = $derived<[number, number]>([min(data.hr), max(data.hr)]);
  const panels = $derived.by((): Panel[] => {
    const out: Panel[] = [];
    if (power) {
      const top = Math.max(topPower, ftpW ?? 0, ...targets.map((t) => Math.max(t.w0, t.w1))) * 1.12 || 100;
      out.push({ key: "power", label: "Power", note: `${avgS < 60 ? `${avgS} s` : `${avgS / 60} min`} average`, unit: "W", values: power, h: 200, lo: 0, hi: top, ref: ftpW ? { v: ftpW, label: `FTP ${ftpW} W` } : undefined });
    }
    if (hr) {
      const lo = Math.max(0, Math.floor((hrRange[0] - 10) / 10) * 10);
      out.push({ key: "hr", label: "Heart rate", unit: "bpm", values: hr, h: 120, lo, hi: hrRange[1] + 5 });
    }
    return out;
  });
  const tops = $derived(panels.reduce<number[]>((acc, p, i) => [...acc, i ? acc[i - 1] + panels[i - 1].h + GAP : TOP], []));
  const total = $derived(panels.reduce((s, p) => s + p.h + GAP, TOP) - GAP + AXIS);
  const yOf = (p: Panel, i: number) => linear(p.lo, p.hi, tops[i] + p.h, tops[i]);

  /** Without a plan: the area under the power line, cut where its zone changes. */
  const zoneRuns = $derived.by(() => {
    const out: { from: number; to: number; zone: number }[] = [];
    if (!power || !ftpW || targets.length) return out;
    power.forEach((v, i) => {
      if (v == null) return;
      const zone = zoneIndex(v / ftpW);
      const last = out.at(-1);
      if (last && last.to === i && last.zone === zone) last.to = i + 1;
      else out.push({ from: i, to: i + 1, zone });
    });
    return out;
  });
  /** Points of a run's area, up to the first point of the next one so that they touch. */
  function runPoints(from: number, to: number, y: (v: number) => number): string {
    const top: string[] = [];
    let end = from;
    for (let i = from; i <= to && i < n; i++) {
      const v = power?.[i];
      if (v == null) break;
      top.push(`${x(i)},${y(v)}`);
      end = i;
    }
    return [`${x(from)},${y(0)}`, ...top, `${x(end)},${y(0)}`].join(" ");
  }
  const clip = $props.id();

  const tAt = $derived(Math.round(cursor != null && cursor >= t0 && cursor <= win.end ? cursor : t0 + win.length / 2));
  const idx = $derived(Math.min(n - 1, Math.max(0, Math.floor(tAt / secPer) - from)));
  const xTicks = $derived.by(() => {
    const step = [30, 60, 300, 600, 900, 1800, 3600, 7200].find((s) => win.length / s <= Math.max(2, width / 110)) ?? 7200;
    const out: number[] = [];
    for (let t = Math.ceil(t0 / step) * step; t <= win.end + 1; t += step) out.push(t);
    return out;
  });
  const valueAt = (p: Panel) => {
    const v = p.values[idx];
    return v == null ? "—" : String(Math.round(v));
  };

  const point = (px: number) => (cursor = t0 + Math.min(1, Math.max(0, (px - ML) / plot)) * (win.length - 1));
  const zoom = (scale: number) => (view = zoomWindow(win, scale, 0.5, len, MIN_S));

  const arrows = scrubKey((dir) => {
    const next = stepIndex(tAt, dir * Math.max(1, Math.round(win.length / 40)), len);
    if (next === tAt) return false;
    if (next < t0) view = panWindow(win, next - t0, len, MIN_S);
    else if (next > win.end) view = panWindow(win, next - win.end, len, MIN_S);
    cursor = next;
    return true;
  });
  function onKey(e: KeyboardEvent) {
    const scale = e.key === "+" || e.key === "=" ? 1 / 1.4 : e.key === "-" ? 1.4 : 0;
    if (!scale || e.ctrlKey || e.metaKey) return arrows(e);
    e.preventDefault();
    zoom(scale);
  }
</script>

{#if panels.length}
  <div class="readout" aria-live="polite">
    <span class="date">{clock(tAt)}</span>
    {#each panels as p (p.key)}
      <span class="kv"><i class={`key ${p.key}`}></i><b>{valueAt(p)}</b> {p.unit} <span class="lbl">{p.label}</span></span>
    {/each}
    {#if len > MIN_S}
      <span class="zoom">
        {#if zoomed}<button class="all" onclick={() => (view = null)}>Whole ride</button>{/if}
        <button class="z" aria-label="Zoom out" disabled={!zoomed} onclick={() => zoom(1.6)}><Icon name="minus" size={20} /></button>
        <button class="z" aria-label="Zoom in" disabled={win.length <= MIN_S} onclick={() => zoom(1 / 1.6)}><Icon name="plus" size={20} /></button>
      </span>
    {/if}
  </div>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div class="chart" bind:clientWidth={width} tabindex="0" onkeydown={onKey} role="group" aria-label="Ride chart. Left and right move the time, plus and minus zoom.">
    {#if width}
      <svg {width} height={total} role="presentation" class:pannable={zoomed}
        {@attach panZoom({ view: () => ({ win, total: len }), plot: () => ({ left: ML, width: plot }), onview: (w) => (view = w.length >= len ? null : w), onpoint: point, min: MIN_S })}>
        <clipPath id={clip}><rect x={ML} y="0" width={plot} height={total} /></clipPath>
        <rect {width} height={total} fill="transparent" />
        {#each panels as p, i (p.key)}
          {@const y = yOf(p, i)}
          {#each niceTicks(p.lo, p.hi, p.h > 120 ? 4 : 2).filter((t) => t >= p.lo && t <= p.hi) as t (t)}
            <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
            <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
          {/each}
          {#if p.ref}
            <line class="ref" x1={ML} x2={width - MR} y1={y(p.ref.v)} y2={y(p.ref.v)} />
          {/if}
          <g clip-path={`url(#${clip})`}>
          {#if p.key === "power"}
            {#each targets as t, k (k)}
              <polygon class="target" fill={ZONES[t.zone].color}
                points={`${xt(t.startS)},${y(0)} ${xt(t.startS)},${y(t.w0)} ${xt(t.endS)},${y(t.w1)} ${xt(t.endS)},${y(0)}`} />
            {/each}
            {#each zoneRuns as z (z.from)}
              <polygon class="target" fill={ZONES[z.zone].color} points={runPoints(z.from, z.to, y)} />
            {/each}
            <path class="line recorded" d={linePath(recorded ?? [], x, (v) => y(Math.min(v, p.hi)))} />
          {/if}
          <path class={`line ${p.key}`} d={linePath(p.values, x, y)} />
          </g>
          <text class="name" x={ML} y={tops[i] - 9}>{p.label} ({p.unit}){p.note ? `, ${p.note}` : ""}</text>
          {#if p.ref}<text class="tick halo" x={width - MR} y={y(p.ref.v) - 5} text-anchor="end">{p.ref.label}</text>{/if}
          {#if p.values[idx] != null}<circle class={`mark ${p.key}`} cx={xt(tAt)} cy={y(p.values[idx] ?? 0)} r="4" />{/if}
        {/each}
        {#each xTicks as t (t)}
          <text class="tick" x={xt(t)} y={total - 4} text-anchor="middle">{clock(t).replace(/:00$/, "")}</text>
        {/each}
        <line class="cursor" x1={xt(tAt)} x2={xt(tAt)} y1={TOP - 4} y2={total - AXIS} />
      </svg>
    {/if}
  </div>
{/if}

<style>
  .readout { display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; align-items: center; font-size: 0.85rem; color: var(--muted); }
  .readout .date { color: var(--text); font-weight: 600; min-width: 4rem; font-variant-numeric: tabular-nums; }
  .kv { display: inline-flex; align-items: center; gap: 0.3rem; }
  .kv b { color: var(--text); font-variant-numeric: tabular-nums; font-size: 0.95rem; }
  .lbl { margin-left: 0.15rem; }
  .key { display: inline-block; width: 14px; height: 2px; border-radius: 1px; flex: none; }
  .key.power, .line.power, .mark.power { --c: var(--primary); }
  .key.hr, .line.hr, .mark.hr { --c: var(--neg); }
  .key { background: var(--c); }
  .chart { margin-top: 0.4rem; border-radius: 8px; touch-action: pan-y; }
  svg { display: block; overflow: visible; }
  .pannable { cursor: grab; user-select: none; }
  .readout { min-height: 44px; }
  .zoom { display: flex; align-items: center; gap: 8px; margin-left: auto; }
  .zoom button { height: 44px; padding: 0 16px; color: var(--primary); font-weight: 600; }
  .zoom .z { display: grid; place-items: center; width: 44px; padding: 0; color: inherit; }
  /* Fingers pinch. */
  @media (pointer: coarse) { .z { display: none !important; } }
  .grid { stroke: var(--line); stroke-width: 1; }
  .ref { stroke: var(--text); stroke-width: 1; stroke-dasharray: 5 4; opacity: 0.6; }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .halo { paint-order: stroke; stroke: var(--low); stroke-width: 4px; stroke-linejoin: round; }
  .name { fill: var(--text); font-size: 13px; font-weight: 600; }
  .target { opacity: 0.32; }
  .line { fill: none; stroke: var(--c); stroke-width: 2; stroke-linejoin: round; }
  .line.recorded { stroke: var(--muted); stroke-width: 1; opacity: 0.35; }
  .mark { fill: var(--c); stroke: var(--low); stroke-width: 2; }
  .cursor { stroke: var(--now); stroke-width: 2; opacity: 0.6; }
</style>
