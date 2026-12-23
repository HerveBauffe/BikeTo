<script lang="ts">
  // Static workout profile: zone-coloured segments over the whole workout (library cards and
  // the workout detail). Same colours as the ride chart (chart.ts). With `ftpW`, hovering
  // (mouse) or tapping (touch) a block lifts it and shows its watts, zone and length (D-49).
  import type { ChartSegment } from "./ride";
  import { powerToY, profileShapes, profileView, segmentLevels, timeToX, type Box } from "./chart";
  import { segmentAt, segmentTip } from "./segmentInfo";

  let { segments, durationS, fixedMax, ftpLine = false, ticks = false, ftpW }: {
    segments: ChartSegment[];
    durationS: number;
    /** Common power scale (fraction of FTP), e.g. for cards. */
    fixedMax?: number;
    ftpLine?: boolean;
    /** Time ticks every 10 or 15 minutes. */
    ticks?: boolean;
    /** Rider FTP: turns on the per-block tips. */
    ftpW?: number;
  } = $props();

  let width = $state(0);
  let height = $state(0);
  /** Index of the block under the pointer, or -1. */
  let hover = $state(-1);

  const box = $derived<Box>({ width, height, padTop: 2 });
  const shapes = $derived(width && height ? profileShapes(segments, durationS, box, fixedMax) : []);
  const view = $derived(profileView(segments, durationS, fixedMax));
  const yFtp = $derived(powerToY(1, view, box));
  const tickTimes = $derived.by(() => {
    if (!ticks || durationS <= 0) return [];
    const step = durationS > 5400 ? 1800 : durationS > 2400 ? 900 : 600;
    const out: number[] = [];
    for (let t = step; t < durationS - step / 3; t += step) out.push(t);
    return out;
  });

  const interactive = $derived(ftpW != null && ftpW > 0);
  const tip = $derived.by(() => {
    const s = hover >= 0 ? segments[hover] : undefined;
    if (!s || !interactive || !width) return null;
    const mid = timeToX(s.startS + s.durationS / 2, view, box);
    const top = powerToY(Math.max(...segmentLevels(s)), view, box);
    return { ...segmentTip(s, ftpW!), x: mid, y: top, edge: mid < width * 0.2 ? "left" : mid > width * 0.8 ? "right" : "mid" };
  });

  function pick(e: PointerEvent) {
    if (!interactive || !width) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const t = view.t0 + ((e.clientX - r.left) / r.width) * (view.t1 - view.t0);
    hover = segmentAt(segments, t);
  }
  function down(e: PointerEvent) {
    if (e.pointerType === "mouse") return;
    const before = hover;
    pick(e);
    if (hover === before) hover = -1; // a second tap on the same block hides its tip
  }
  function leave(e: PointerEvent) {
    if (e.pointerType === "mouse") hover = -1;
  }
</script>

<div class="wrap" class:interactive>
  <div
    class="profile"
    bind:clientWidth={width}
    bind:clientHeight={height}
    onpointermove={(e) => { if (e.pointerType === "mouse") pick(e); }}
    onpointerdown={down}
    onpointerleave={leave}
    role="presentation"
  >
    {#if width && height}
      <svg {width} {height} aria-hidden="true" class:dim={tip != null}>
        {#each tickTimes as t (t)}
          {@const x = timeToX(t, view, box)}
          <line class="tick" x1={x} x2={x} y1="0" y2={height} />
          <text class="tick-label" x={x + 3} y="12">{Math.round(t / 60)}′</text>
        {/each}
        {#each shapes as s (s.index)}
          <polygon points={s.points} fill={s.color} stroke={s.color} stroke-width={s.stroke} class:on={s.index === hover} />
        {/each}
        {#if ftpLine}<line class="ftp" x1="0" x2={width} y1={yFtp} y2={yFtp} />{/if}
      </svg>
    {/if}
  </div>
  {#if tip}
    <div class="tip {tip.edge}" style:left="{tip.x}px" style:top="{tip.y}px" role="status">
      <strong>{tip.power}</strong>
      <span>{tip.detail}</span>
    </div>
  {/if}
</div>

<style>
  .wrap { position: relative; width: 100%; height: 100%; }
  .profile { position: relative; width: 100%; height: 100%; overflow: hidden; }
  .interactive .profile { cursor: crosshair; touch-action: pan-y; }
  svg { position: absolute; inset: 0; display: block; filter: var(--zone-filter); }
  polygon { stroke-linejoin: round; transition: opacity 120ms ease; }
  svg.dim polygon { opacity: 0.45; }
  svg.dim polygon.on { opacity: 1; }
  .ftp { stroke: currentColor; stroke-dasharray: 4 5; stroke-width: 1.5; opacity: 0.45; }
  .tick { stroke: var(--high); stroke-width: 1; }
  .tick-label { fill: var(--muted); font-size: 11px; }

  /* The tip floats just above the block's top edge, pinned inside the chart near its sides. */
  .tip {
    position: absolute; z-index: 2; pointer-events: none;
    transform: translate(-50%, calc(-100% - 8px));
    display: flex; flex-direction: column; align-items: center; gap: 0.05rem;
    padding: 0.4rem 0.7rem; border-radius: 10px; white-space: nowrap;
    background: color-mix(in srgb, var(--high) 92%, var(--text));
    box-shadow: 0 6px 18px rgb(0 0 0 / 0.28);
    font-variant-numeric: tabular-nums; line-height: 1.2;
  }
  .tip.left { transform: translate(-12px, calc(-100% - 8px)); align-items: flex-start; }
  .tip.right { transform: translate(calc(-100% + 12px), calc(-100% - 8px)); align-items: flex-end; }
  .tip strong { font-size: 1rem; font-weight: 650; color: var(--text); }
  .tip span { font-size: 0.8rem; color: var(--muted); }
  @media (prefers-reduced-motion: reduce) { polygon { transition: none; } }
</style>
