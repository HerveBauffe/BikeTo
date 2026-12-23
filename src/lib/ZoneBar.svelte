<script lang="ts">
  // A zone bar: one colored segment per zone, a value pill on every boundary. With `onmove` the
  // pills drag (mouse or touch; a focused pill moves 1 bpm per arrow key, 10 with Shift, Home and
  // End jump to the ends of its range); without it the bar is read-only (power zones, D-29).
  // The bar draws and reports; the draft and the clamping live with the caller (`zoneBar.ts`).
  import type { Snippet } from "svelte";
  import { valueToPct, xToValue, type Domain } from "./zoneBar";

  let {
    zones, bounds, domain, unit, label, ranges, changed = [], onmove, end,
  }: {
    /** Segment names and colors, left to right: one more than `bounds`. */
    zones: { name: string; color: string }[];
    /** Upper value of every zone but the last, ascending. */
    bounds: number[];
    domain: Domain;
    unit: string;
    label: string;
    /** Allowed `[min, max]` of each boundary (editable bars). */
    ranges?: [number, number][];
    /** Boundaries that differ from what is stored. */
    changed?: number[];
    /** A boundary was dragged or nudged to this whole value. */
    onmove?: (i: number, v: number) => void;
    /** Content for the right end of the bar (the (i) button). */
    end?: Snippet;
  } = $props();

  let track: HTMLDivElement | undefined = $state();
  let dragging = $state<number | null>(null);
  const editable = $derived(!!onmove);
  const edges = $derived([0, ...bounds.map((b) => valueToPct(b, domain)), 100]);

  function pointerValue(e: PointerEvent): number {
    const r = track!.getBoundingClientRect();
    return xToValue(e.clientX - r.left, r.width, domain);
  }

  function down(e: PointerEvent, i: number) {
    if (!editable || e.button > 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = i;
    e.preventDefault();
  }
  function move(e: PointerEvent, i: number) {
    if (dragging === i && track) onmove?.(i, pointerValue(e));
  }
  function up(i: number) {
    if (dragging === i) dragging = null;
  }

  function key(e: KeyboardEvent, i: number) {
    if (!editable) return;
    const d = e.shiftKey ? 10 : 1;
    const to = e.key === "ArrowRight" || e.key === "ArrowUp" ? bounds[i] + d
      : e.key === "ArrowLeft" || e.key === "ArrowDown" ? bounds[i] - d
      : e.key === "Home" ? (ranges?.[i][0] ?? bounds[i])
      : e.key === "End" ? (ranges?.[i][1] ?? bounds[i])
      : null;
    if (to == null) return;
    e.preventDefault();
    onmove?.(i, to);
  }
</script>

<div class="bar" class:editable role={editable ? "group" : "img"} aria-label={label}>
  <div class="track" bind:this={track}>
    {#each zones as z, i (z.name)}
      <div class="seg" class:first={i === 0} class:last={i === zones.length - 1} style:left="{edges[i]}%" style:width="{edges[i + 1] - edges[i]}%" style:background={z.color}>
        <span class="zn">{z.name}</span>
      </div>
    {/each}
    {#each bounds as b, i (i)}
      {#if editable}
        <div
          class="pill drag" class:active={dragging === i} class:edited={changed.includes(i)}
          style:left="{edges[i + 1]}%" role="slider" tabindex="0" aria-orientation="horizontal"
          aria-label="{zones[i].name} to {zones[i + 1].name} boundary" aria-valuenow={b} aria-valuetext="{b} {unit}"
          aria-valuemin={ranges?.[i][0]} aria-valuemax={ranges?.[i][1]}
          onpointerdown={(e) => down(e, i)} onpointermove={(e) => move(e, i)} onpointerup={() => up(i)} onpointercancel={() => up(i)}
          onkeydown={(e) => key(e, i)}
        >{b}</div>
      {:else}
        <div class="pill" style:left="{edges[i + 1]}%">{b}</div>
      {/if}
    {/each}
    {#if end}<span class="end">{@render end()}</span>{/if}
  </div>
</div>

<style>
  .bar { padding: 0.9rem 0 0.4rem; }
  .track { position: relative; height: 3rem; border-radius: 14px; }
  .seg { position: absolute; top: 0; bottom: 0; display: flex; align-items: center; justify-content: center; overflow: hidden; color: #17181c; }
  .seg.first { border-radius: 14px 0 0 14px; }
  .seg.last { border-radius: 0 14px 14px 0; }
  .zn { font-weight: 700; font-size: 0.95rem; opacity: 0.8; pointer-events: none; }
  .pill {
    position: absolute; top: 50%; transform: translate(-50%, -50%); z-index: 2; min-width: 2.7rem; padding: 0.3rem 0.5rem; text-align: center;
    border-radius: 999px; background: #15171c; color: #fff; font-weight: 700; font-size: 0.95rem; font-variant-numeric: tabular-nums;
    box-shadow: 0 0 0 2px var(--low); user-select: none; -webkit-user-select: none;
  }
  .pill::before { content: ""; position: absolute; left: 50%; top: -0.5rem; bottom: -0.5rem; width: 2px; margin-left: -1px; background: #15171c; z-index: -1; border-radius: 1px; }
  .pill.drag { cursor: ew-resize; touch-action: none; min-height: 2.5rem; display: inline-grid; place-items: center; }
  .pill.drag:hover { box-shadow: 0 0 0 2px var(--low), 0 0 0 4px color-mix(in srgb, var(--primary) 60%, transparent); }
  .pill.edited { background: var(--primary); color: #101114; }
  .pill.edited::before { background: var(--primary); }
  .pill.active { z-index: 4; box-shadow: 0 0 0 2px var(--low), 0 0 0 4px var(--primary); }
  .pill:focus-visible { outline-offset: 2px; z-index: 4; }
  /* A phone: read-only values go under the bar, clear of the zone names. */
  @media (max-width: 560px) {
    .bar:not(.editable) { padding-bottom: 2rem; }
    .pill:not(.drag) { top: calc(100% + 0.9rem); min-width: 0; padding: 0; background: none; box-shadow: none; color: inherit; font-size: 0.88rem; }
    .pill:not(.drag)::before { display: none; }
    .bar:not(.editable) .seg.last { justify-content: flex-start; padding-left: 0.5rem; box-sizing: border-box; }
  }
  .end { position: absolute; right: 0.5rem; top: 50%; transform: translateY(-50%); z-index: 3; color: #17181c; }
  .end :global(.i) { color: #17181c; opacity: 0.75; }
  .end :global(.i:hover), .end :global(.i[aria-expanded="true"]) { color: #000; opacity: 1; }
</style>
