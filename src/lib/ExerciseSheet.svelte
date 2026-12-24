<script lang="ts">
  // One exercise of a strength session, large: the figure, the dose and the cue the watch shows too (D-63).
  // For reference: the watch counts the reps and the rest.
  import Figure, { motion } from "./Figure.svelte";
  import Sheet from "./Sheet.svelte";
  import type { Snippet } from "svelte";
  import { doseLine, type PlannedExercise } from "./strength";

  let { exercises, index = $bindable(0), onclose, children }: { exercises: PlannedExercise[]; index: number; onclose: () => void; /** More about it, under the cue. */ children?: Snippet } = $props();
  const e = $derived(exercises[index]);
</script>

<Sheet label={e.label} {onclose}>
  <div class="figure"><Figure exercise={e.exercise} /></div>
  <h2>{e.label}</h2>
  <p class="dose">{doseLine(e)}</p>
  <p class="cue">{e.cue}</p>
  {@render children?.()}
  <div class="group">
    <button disabled={index === 0} onclick={() => index--}>Previous</button>
    <button onclick={() => (motion.on = !motion.on)}>{motion.on ? "Pause" : "Play"}</button>
    <button disabled={index === exercises.length - 1} onclick={() => index++}>Next</button>
  </div>
</Sheet>

<style>
  .figure { height: min(44dvh, 380px); padding: 12px; border-radius: 28px; background: var(--mid); }
  h2 { margin: 20px 0 0; font-size: 1.6rem; line-height: 1.25; }
  .dose { margin: 4px 0 0; color: var(--muted); }
  .cue { min-height: 6em; margin: 14px 0 20px; max-width: 60ch; font-size: 1.05rem; line-height: 1.5; }
  .group { display: flex; gap: 3px; }
  .group button { flex: 1 1 0; min-height: 56px; border-radius: 8px; font-weight: 600; background: var(--secondary-container); color: var(--on-secondary-container); }
  .group button:first-child { border-top-left-radius: 28px; border-bottom-left-radius: 28px; }
  .group button:last-child { border-top-right-radius: 28px; border-bottom-right-radius: 28px; }
</style>
