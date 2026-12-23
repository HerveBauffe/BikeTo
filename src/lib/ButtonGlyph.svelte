<script lang="ts">
  // A tiny drawing of one Zwift Ride button: D-pad square, round face button, shifter pill, side label.
  import type { Button } from "./devices";
  import { glyphFor } from "./buttonHints";

  let { button }: { button: Button } = $props();
  const g = $derived(glyphFor(button));
</script>

<span class="glyph {g.kind}" title={g.title} aria-hidden="true">{g.text}</span>

<style>
  .glyph {
    display: inline-flex; align-items: center; justify-content: center;
    min-width: 1.35rem; height: 1.35rem; padding: 0 0.3rem; box-sizing: border-box;
    font: 700 0.75rem/1 inherit; border: 1.5px solid color-mix(in srgb, currentColor 60%, transparent);
  }
  .dpad { border-radius: 0.3rem; font-size: 0.6rem; }
  .face { border-radius: 999px; padding: 0; width: 1.35rem; }
  .shifter { border-radius: 0.2rem 0.2rem 0.55rem 0.55rem; font-size: 0.95rem; }
  .side { border-radius: 999px; font-size: 0.7rem; }
</style>
