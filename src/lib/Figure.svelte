<script lang="ts" module>
  /** One switch for every figure on screen; still at first when the phone asks for less motion. */
  export const motion = $state({ on: typeof matchMedia !== "function" || !matchMedia("(prefers-reduced-motion: reduce)").matches });
</script>

<script lang="ts">
  // A strength exercise shown as a looping figure (D-63). Decorative: the cue says the same in words.
  import { FIGURES, drawFigure } from "./figures";

  let { exercise }: { exercise: string } = $props();
  const f = $derived(FIGURES[exercise]);
  /** Where the loop is (ms); a still figure shows its second pose, the telling one. */
  let at = $state<number | null>(null);

  $effect(() => {
    void f;
    at = null;
  });
  $effect(() => {
    if (!motion.on) return;
    let last: number | null = null;
    let frame = requestAnimationFrame(function tick(now) {
      // About 30 images a second are enough, and spare the battery.
      if (last == null || now - last >= 30) {
        at = (at ?? 0) + (last == null ? 0 : Math.min(now - last, 100));
        last = now;
      }
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  });
</script>

{#if f}<svg viewBox={f.vb} aria-hidden="true">{@html drawFigure(f, at ?? f.k[1][0])}</svg>{/if}

<style>
  svg { display: block; width: 100%; height: 100%; --far: color-mix(in srgb, var(--primary) 60%, var(--low)); }
  svg :global(:is(polyline, path)) { fill: none; stroke-linecap: round; stroke-linejoin: round; }
  svg :global(.near) { stroke: var(--primary); }
  svg :global(.far) { stroke: var(--far); }
  svg :global(.body) { stroke: var(--on-primary-container); }
  svg :global(.fill) { fill: var(--on-primary-container); }
  svg :global(.floor) { stroke: var(--outline); stroke-width: 1.6; }
  svg :global(.prop) { fill: var(--outline); }
  svg :global(.weight) { fill: var(--text); }
  svg :global(.hub) { fill: var(--low); }
  svg :global(.grip) { stroke: var(--text); }
  svg :global(.band) { stroke: var(--text); }
  svg :global(.bar) { stroke: var(--outline); stroke-width: 4; }
</style>
