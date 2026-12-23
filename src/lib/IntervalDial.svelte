<script lang="ts">
  // The Ride screen's countdown: a wavy ring that empties with the step, the time left in it and
  // where it stands among its repeats.
  import { clock } from "./format";
  import { wavyArc } from "./cog";

  let { label, remainingS, durationS, color, rep }: {
    label: string; remainingS: number | null; durationS: number; color: string; rep: { index: number; count: number } | null;
  } = $props();

  /** Past this many repeats, the count alone. */
  const MAX_RUNGS = 10;
  const left = $derived(remainingS ?? durationS);
  const f = $derived(durationS > 0 ? Math.min(1, Math.max(0, left / durationS)) : 0);
  const text = $derived(clock(left));
</script>

<div class="dial" role="timer" aria-label={`${label}: ${text} left`}>
  <svg viewBox="0 0 340 340" aria-hidden="true">
    {#if f < 0.95}<path class="track" d={wavyArc(170, 170, 150, 0, 1, f + 0.022, 0.978)} />{/if}
    {#if f > 0}<path class="ring" d={wavyArc(170, 170, 150, 7, 14, 0, f)} stroke={color} />{/if}
  </svg>
  <span class="label">{label}</span>
  <b class:mid={text.length === 5} class:long={text.length > 5}>{text}</b>
  {#if rep}
    {#if rep.count <= MAX_RUNGS}
      <span class="rungs" aria-hidden="true">
        {#each { length: rep.count } as _, i (i)}<i class:done={i + 1 < rep.index} class:now={i + 1 === rep.index}></i>{/each}
      </span>
    {/if}
    <span class="rep">{rep.index} of {rep.count}</span>
  {/if}
</div>

<style>
  .dial { position: relative; container-type: size; width: 100%; aspect-ratio: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; }
  svg { position: absolute; inset: 0; width: 100%; height: 100%; fill: none; stroke-linecap: round; stroke-linejoin: round; filter: var(--zone-filter); }
  .track { stroke: var(--highest); stroke-width: 15; }
  .ring { stroke-width: 17; }
  .label { color: var(--muted); font-size: max(0.85rem, 5.4cqw); font-weight: 600; }
  b { font-size: 27cqw; line-height: 1.05; font-weight: 800; letter-spacing: -0.03em; font-variant-numeric: tabular-nums; }
  b.mid { font-size: 22cqw; }
  b.long { font-size: 18cqw; }
  .rungs { display: flex; gap: 4px; width: 34%; margin-top: 3cqw; }
  .rungs i { flex: 1; height: 8px; border-radius: 4px; background: var(--highest); }
  .rungs .done { background: var(--primary); }
  .rungs .now { background: var(--now); }
  .rep { margin-top: 2cqw; font-size: max(0.85rem, 4.8cqw); font-weight: 600; }
</style>
