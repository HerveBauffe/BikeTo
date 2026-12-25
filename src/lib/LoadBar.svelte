<script lang="ts">
  // "106 of 90 TSS +16" over its bar: ridden against planned (see `loadBar`). Takes the colour around it.
  // Time works the same, in minutes: "4h20 of 9h". Without `diff`, the week is still under way.
  import { loadBar } from "./calendarView";

  let { done, planned, unit = "TSS", text = (v) => String(Math.round(v)), diff = true }: {
    done: number; planned: number; unit?: string; text?: (v: number) => string; diff?: boolean;
  } = $props();
  const b = $derived(loadBar(done, planned, text));
</script>

<span class="load">
  <span class="line"><b>{text(done)}</b><span class="of">of {text(planned)}{#if unit}<span class="unit">&nbsp;{unit}</span>{/if}</span>{#if diff}<b class="diff" class:warn={b.tooMuch}>{b.diff}</b>{/if}</span>
  <span class="bar" class:over={b.extra > 0} aria-hidden="true"><i style:width="{b.done}%"></i>{#if b.extra > 0}<i class="extra" class:warn={b.tooMuch}></i>{/if}</span>
</span>

<style>
  .load { display: block; width: 100%; container-type: inline-size; font-variant-numeric: tabular-nums; }
  .line { display: flex; align-items: baseline; gap: 4px; font-size: 0.82rem; line-height: 20px; white-space: nowrap; }
  .line b { font-size: 1.06rem; font-weight: 700; }
  .of { opacity: 0.8; }
  .line .diff { margin-left: auto; font-size: 0.82rem; }
  .bar { display: flex; gap: 2px; height: 6px; margin-top: 6px; border-radius: 3px; background: color-mix(in srgb, currentColor 20%, transparent); overflow: hidden; }
  .bar.over { background: transparent; }
  i { flex: none; border-radius: 3px; background: var(--primary); }
  .over i:first-child { flex-shrink: 1; border-radius: 3px 1px 1px 3px; }
  .extra { flex: 1 0 4px; border-radius: 1px 3px 3px 1px; background: currentColor; }
  .diff.warn { color: var(--warn); }
  .extra.warn { background: var(--warn); }
  @container (max-width: 136px) { .unit { display: none; } }
  @container (max-width: 112px) { .line { gap: 3px; font-size: 0.72rem; } .line b { font-size: 0.86rem; } .line .diff { font-size: 0.72rem; } }
  @container (max-width: 78px) { .of { display: none; } }
</style>
