<script lang="ts">
  // Ride chart for the activity detail: power and heart rate as stacked panels that
  // share the time axis (one y-scale each: no dual axis). Power jumps from second to second, so
  // its line is an average over some seconds, with the recorded power faint behind it. The colour
  // under it is the power zone: the planned steps when there are some, else the zone ridden. A shared cursor shows the values at that time; focus + left/right moves it
  // (big steps), hover / drag with a pointer.
  import type { ActivityAnalysis } from "./analytics";
  import { clock } from "./format";
  import { downsample, hasValues, linePath, linear, nearestIndex, niceTicks, rolling, smoothingS } from "./dashboardView";
  import { scrubKey, stepIndex } from "./scrub";
  import { ZONES, zoneIndex } from "./chart";
  import type { TargetPiece } from "./workoutFit";

  // `targets`: the planned workout as zone-colored blocks behind the power line (activity seconds).
  let { data, ftpW = null, targets = [], outdoor = false }: { data: ActivityAnalysis; ftpW?: number | null; targets?: TargetPiece[]; outdoor?: boolean } = $props();

  let width = $state(0);
  let el = $state<HTMLElement>();
  let cursor = $state<number | null>(null);

  const ML = 40;
  const MR = 10;
  const GAP = 30; // room for the next panel's name
  const TOP = 24;
  const AXIS = 20;

  const len = $derived(Math.max(data.power.length, data.hr.length));
  const buckets = $derived(Math.max(2, Math.min(len, Math.floor((width - ML - MR) / 2))));
  const avgS = $derived(smoothingS(len, width - ML - MR, outdoor));
  const recorded = $derived(hasValues(data.power) ? downsample(data.power, buckets) : null);
  const power = $derived(recorded && downsample(rolling(data.power, avgS), buckets));
  const hr = $derived(hasValues(data.hr) ? downsample(data.hr, buckets) : null);
  const n = $derived(Math.max(power?.length ?? 0, hr?.length ?? 0));
  const secPer = $derived(n ? len / n : 1);
  const x = $derived(linear(0, Math.max(1, n - 1), ML, Math.max(ML + 1, width - MR)));

  interface Panel { key: string; label: string; note?: string; unit: string; values: (number | null)[]; h: number; lo: number; hi: number; ref?: { v: number; label: string } }
  const max = (s: (number | null)[]) => Math.max(0, ...s.filter((v): v is number => v != null));
  const min = (s: (number | null)[]) => Math.min(...s.filter((v): v is number => v != null));
  const panels = $derived.by((): Panel[] => {
    const out: Panel[] = [];
    if (power) {
      const top = Math.max(max(power), ftpW ?? 0, ...targets.map((t) => Math.max(t.w0, t.w1))) * 1.12 || 100;
      out.push({ key: "power", label: "Power", note: `${avgS < 60 ? `${avgS} s` : `${avgS / 60} min`} average`, unit: "W", values: power, h: 200, lo: 0, hi: top, ref: ftpW ? { v: ftpW, label: `FTP ${ftpW} W` } : undefined });
    }
    if (hr) {
      const lo = Math.max(0, Math.floor((min(hr) - 10) / 10) * 10);
      out.push({ key: "hr", label: "Heart rate", unit: "bpm", values: hr, h: 120, lo, hi: max(hr) + 5 });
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

  const idx = $derived(cursor == null || cursor >= n ? Math.floor((n - 1) / 2) : cursor);
  const tAt = $derived(Math.round(idx * secPer));
  const xTicks = $derived.by(() => {
    const step = [60, 300, 600, 900, 1800, 3600, 7200].find((s) => len / s <= Math.max(2, width / 110)) ?? 7200;
    const out: number[] = [];
    for (let t = 0; t <= len; t += step) out.push(t);
    return out;
  });
  const xt = (t: number) => x(t / secPer);
  const valueAt = (p: Panel) => {
    const v = p.values[idx];
    return v == null ? "—" : String(Math.round(v));
  };

  function onPointer(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    cursor = nearestIndex(n, e.clientX - r.left, ML, width - MR);
  }

  const onKey = scrubKey((dir) => {
    const next = stepIndex(idx, dir * Math.max(1, Math.round(n / 40)), n);
    if (next === idx) return false;
    cursor = next;
    return true;
  });
</script>

{#if panels.length}
  <div class="readout" aria-live="polite">
    <span class="date">{clock(tAt)}</span>
    {#each panels as p (p.key)}
      <span class="kv"><i class={`key ${p.key}`}></i><b>{valueAt(p)}</b> {p.unit} <span class="lbl">{p.label}</span></span>
    {/each}
  </div>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div class="chart" bind:this={el} bind:clientWidth={width} tabindex="0" onkeydown={onKey} role="group" aria-label="Ride chart. Left and right move the time.">
    {#if width}
      <svg {width} height={total} role="presentation" onpointermove={onPointer} onpointerdown={onPointer}>
        {#each panels as p, i (p.key)}
          {@const y = yOf(p, i)}
          {#each niceTicks(p.lo, p.hi, p.h > 120 ? 4 : 2).filter((t) => t >= p.lo && t <= p.hi) as t (t)}
            <line class="grid" x1={ML} x2={width - MR} y1={y(t)} y2={y(t)} />
            <text class="tick" x={ML - 6} y={y(t) + 4} text-anchor="end">{t}</text>
          {/each}
          {#if p.ref}
            <line class="ref" x1={ML} x2={width - MR} y1={y(p.ref.v)} y2={y(p.ref.v)} />
          {/if}
          {#if p.key === "power"}
            {#each targets as t, k (k)}
              <polygon class="target" fill={ZONES[t.zone].color}
                points={`${xt(t.startS)},${y(0)} ${xt(t.startS)},${y(t.w0)} ${xt(t.endS)},${y(t.w1)} ${xt(t.endS)},${y(0)}`} />
            {/each}
            {#each zoneRuns as z (z.from)}
              <polygon class="target" fill={ZONES[z.zone].color} points={runPoints(z.from, z.to, y)} />
            {/each}
            <clipPath id={clip}><rect x={ML} y={tops[i]} width={Math.max(0, width - ML - MR)} height={p.h} /></clipPath>
            <path class="line recorded" clip-path={`url(#${clip})`} d={linePath(recorded ?? [], x, y)} />
          {/if}
          <text class="name" x={ML} y={tops[i] - 9}>{p.label} ({p.unit}){p.note ? `, ${p.note}` : ""}</text>
          <path class={`line ${p.key}`} d={linePath(p.values, x, y)} />
          {#if p.ref}<text class="tick halo" x={width - MR} y={y(p.ref.v) - 5} text-anchor="end">{p.ref.label}</text>{/if}
          {#if p.values[idx] != null}<circle class={`mark ${p.key}`} cx={x(idx)} cy={y(p.values[idx] ?? 0)} r="4" />{/if}
        {/each}
        {#each xTicks as t (t)}
          <text class="tick" x={xt(t)} y={total - 4} text-anchor="middle">{clock(t).replace(/:00$/, "")}</text>
        {/each}
        <line class="cursor" x1={x(idx)} x2={x(idx)} y1={TOP - 4} y2={total - AXIS} />
      </svg>
    {/if}
  </div>
{/if}

<style>
  .readout { display: flex; flex-wrap: wrap; gap: 0.3rem 1.1rem; align-items: baseline; font-size: 0.85rem; color: var(--muted); min-height: 1.4rem; }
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
