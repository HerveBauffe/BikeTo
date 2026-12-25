<script lang="ts">
  // Aerobic progress: the watts for a given heart rate over the last year, indoors and outdoors apart.
  // The figures above the chart are those under the cursor (today by default); they are its legend.
  // Hover, tap or drag, or focus and left/right.
  import { dayOf, type Aerobic } from "./analytics";
  import { aerobicSays } from "./aerobic";
  import { dateTicks, datedLabel, domain, linePath, linear, nearestIndex, niceTicks } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";

  let { data }: { data: Aerobic } = $props();

  let width = $state(0);
  let cursor = $state<number | null>(null);
  const today = dayOf();

  const H = 150;
  const MT = 10;
  const ML = 36;
  const MR = 10;
  const AXIS = 20;

  const pts = $derived(data.points);
  const n = $derived(pts.length);
  const idx = $derived(cursor ?? n - 1);
  const at = $derived(pts[idx]);
  const dom = $derived(domain(pts.flatMap((p) => [p.indoor, p.outdoor]).filter((v): v is number => v != null), false, 0.12));
  const x = $derived(linear(0, Math.max(1, n - 1), ML, Math.max(ML + 1, width - MR)));
  const y = $derived(linear(dom[0], dom[1], MT + H, MT));
  const yTicks = $derived(niceTicks(dom[0], dom[1], 3).filter((t) => t >= dom[0] && t <= dom[1]));
  const xTicks = $derived(dateTicks(pts.map((p) => p.date), Math.max(2, Math.floor(width / 80))).filter((t) => x(t.index) < width - 24));
  const lines = $derived((["outdoor", "indoor"] as const).map((key) => {
    const v = pts.map((p) => p[key]);
    return {
      key,
      d: linePath(v, x, y),
      /** A week with none on either side has no line to be on. */
      alone: v.flatMap((w, i) => (w != null && v[i - 1] == null && v[i + 1] == null ? [i] : [])),
      v,
    };
  }));

  const point = (e: PointerEvent) => {
    cursor = nearestIndex(n, e.clientX - (e.currentTarget as Element).getBoundingClientRect().left, ML, width - MR);
  };
  const onKey = scrubKey((dir) => {
    const next = stepIndex(idx, dir, n);
    if (next === idx) return false;
    cursor = next;
    return true;
  });
</script>

<h2>Aerobic progress</h2>
<p class="hero"><b>{Math.round(data.nowW)} W</b><span>at {data.bpm} bpm, {data.indoors ? "indoors" : "outdoors"}</span></p>
<p>{aerobicSays(data, today)}</p>
<div class="readout" aria-live="polite">
  <span class="date">{datedLabel(at.date, today)}</span>
  <span class="kv"><i class="indoor"></i>{#if at.indoor != null}<b>{Math.round(at.indoor)} W</b>{:else}—{/if} indoors</span>
  <span class="kv"><i class="outdoor"></i>{#if at.outdoor != null}<b>{Math.round(at.outdoor)} W</b>{:else}—{/if} outdoors</span>
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="chart" bind:clientWidth={width} tabindex="0" onkeydown={onKey} role="group" aria-label="Watts at {data.bpm} bpm over a year. Left and right change the week.">
  {#if width}
    <svg {width} height={MT + H + AXIS} role="presentation" onpointermove={point} onpointerdown={point}>
      {#each yTicks as t (t)}
        <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
        <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
      {/each}
      {#each xTicks as t (t.index)}<text class="tick" x={x(t.index)} y={MT + H + AXIS - 4} text-anchor="middle">{t.label}</text>{/each}
      <line class="cursor" x1={x(idx)} x2={x(idx)} y1={MT} y2={MT + H} />
      {#each lines as l (l.key)}
        <path class="line {l.key}" d={l.d} />
        {#each l.alone as i (i)}<circle class="dot {l.key}" cx={x(i)} cy={y(l.v[i]!)} r="2.5" />{/each}
        {#if l.v[idx] != null}<circle class="mark {l.key}" cx={x(idx)} cy={y(l.v[idx]!)} r="4.5" />{/if}
      {/each}
    </svg>
  {/if}
</div>
<p class="muted">From the steady easy parts of your rides, six weeks at a time. Heat and tiredness move it by a few watts.</p>

<style>
  h2 { margin: 0; font-size: 1.12rem; font-weight: 600; }
  p { margin: 0; }
  .hero { display: flex; align-items: baseline; flex-wrap: wrap; gap: 0 12px; }
  .hero b { font-size: 2.6rem; line-height: 1.1; font-weight: 800; letter-spacing: -0.02em; }
  .hero span { color: var(--muted); font-weight: 600; }
  .readout { display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; align-items: center; min-height: 1.4rem; color: var(--muted); font-size: 0.88rem; font-variant-numeric: tabular-nums; }
  .date { min-width: 6rem; color: var(--text); font-weight: 600; }
  .kv { display: inline-flex; align-items: center; gap: 0.35rem; }
  .kv b { color: var(--text); }
  .kv i { flex: none; width: 14px; height: 4px; border-radius: 2px; }
  i.indoor { background: var(--primary); }
  i.outdoor { background: var(--series-2); }
  .chart { border-radius: 8px; touch-action: pan-y; }
  svg { display: block; overflow: visible; }
  .grid { stroke: var(--line); }
  .tick { fill: var(--muted); font-size: 13px; font-variant-numeric: tabular-nums; }
  .cursor { stroke: var(--now); stroke-width: 2; opacity: 0.6; }
  .line { fill: none; stroke-width: 2.5; stroke-linejoin: round; stroke-linecap: round; }
  .line.indoor { stroke: var(--primary); stroke-width: 4; }
  .line.outdoor { stroke: var(--series-2); }
  .mark { stroke: var(--low); stroke-width: 2; }
  .mark.indoor, .dot.indoor { fill: var(--primary); }
  .mark.outdoor, .dot.outdoor { fill: var(--series-2); }
  .muted { font-size: 0.88rem; }
</style>
