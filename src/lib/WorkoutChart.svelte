<script lang="ts">
  // Workout chart: zone-coloured segments, FTP line, what is still to ride dimmed, position
  // marker and the actual power trace. Free rides show a rolling 10-minute window of the trace.
  import type { RideInfo } from "./ride";
  import {
    isOpenEnded, powerMax, powerToY, roundShapes, segmentShapes, timeToX, timeWindow, tracePoints,
    type Box, type TracePoint, type View,
  } from "./chart";

  let { info, elapsedS = 0, trace = [], done = false }: {
    info: RideInfo; elapsedS?: number; trace?: TracePoint[];
    /** A finished ride: no position marker, and a free ride whole. */
    done?: boolean;
  } = $props();

  let width = $state(0);
  let height = $state(0);

  const openEnded = $derived(isOpenEnded(info.segments));
  const view = $derived.by((): View => {
    const [t0, t1] = openEnded && done ? [0, Math.max(60, elapsedS)] : timeWindow(info.durationS, elapsedS, openEnded);
    const traceMax = info.ftpW > 0 ? Math.max(0, ...trace.map((p) => p.w)) / info.ftpW : 0;
    return { t0, t1, pMax: powerMax(openEnded ? [] : info.segments, [traceMax]) };
  });
  const box = $derived<Box>({ width, height, padTop: 4 });
  const shapes = $derived(width && height && !openEnded ? roundShapes(segmentShapes(info.segments, view, box), box) : []);
  const line = $derived(width && height ? tracePoints(trace, info.ftpW, view, box) : "");
  /** The trace closed down to the axis (free ride). */
  const area = $derived.by(() => {
    const pts = openEnded && line ? line.split(" ") : [];
    return pts.length > 1 ? `${pts[0].split(",")[0]},${height} ${line} ${pts.at(-1)!.split(",")[0]},${height}` : "";
  });
  const xNow = $derived(timeToX(Math.min(Math.max(elapsedS, view.t0), view.t1), view, box));
  const yFtp = $derived(powerToY(1, view, box));
</script>

<div class="chart" bind:clientWidth={width} bind:clientHeight={height}>
  {#if width && height}
    <svg {width} {height} role="img" aria-label={openEnded ? done ? "Power ridden" : "Power over the last 10 minutes" : "Workout profile with the power ridden"}>
      {#each shapes as s (s.index)}
        <polygon points={s.points} fill={s.color} stroke={s.color} stroke-width={s.stroke} />
      {/each}
      {#if !openEnded}<rect class="ahead" x={xNow} y="0" width={Math.max(0, width - xNow)} height={height} />{/if}
      {#if area}<polygon class="area" points={area} />{/if}
      <line class="ftp" x1="0" x2={width} y1={yFtp} y2={yFtp} />
      {#if openEnded}<text class="ftp-label" x="0" y={yFtp + 15}>FTP {info.ftpW} W</text>{/if}
      {#if line}<polyline class="trace" points={line} />{/if}
      {#if !done}<line class="now" x1={xNow} x2={xNow} y1="2" y2={height - 2} />{/if}
    </svg>
  {/if}
</div>

<style>
  .chart { position: relative; width: 100%; height: 100%; overflow: hidden; }
  svg { position: absolute; inset: 0; display: block; }
  polygon { stroke-linejoin: round; filter: var(--zone-filter); }
  .area { fill: var(--primary); opacity: 0.25; filter: none; }
  .ahead { fill: var(--bg); opacity: 0.5; }
  .ftp { stroke: var(--muted); stroke-dasharray: 4 5; stroke-width: 1.5; }
  .ftp-label { fill: var(--muted); font-size: 13px; }
  .trace { fill: none; stroke: var(--text); stroke-width: 2; stroke-linejoin: round; }
  .now { stroke: var(--now); stroke-width: 4; stroke-linecap: round; }
</style>
