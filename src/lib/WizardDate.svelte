<script lang="ts">
  // A date field for the plan wizard: the native date picker (mouse and touch first, D-36), with
  // the day spelled out under it. Days before `min` (or after `max`) are clamped. The parent owns
  // the value.
  import type { Day } from "./analytics";
  import { dayLabel, isDay, stepDay } from "./planWizard";

  let {
    label,
    value,
    min,
    max = null,
    onchange,
    hint = "",
    inline = false,
  }: { label: string; value: Day; min: Day; max?: Day | null; onchange: (d: Day) => void; hint?: string; /** Label before the field, nothing under it. */ inline?: boolean } = $props();

  function typed(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    if (isDay(el.value)) {
      const d = stepDay(el.value, 0, min);
      onchange(max && d > max ? max : d);
    }
    el.value = value;
  }
</script>

<label class="wd" class:inline>
  <span class="label">{label}</span>
  <input type="date" {value} {min} max={max ?? undefined} onchange={typed} />
  {#if !inline}<span class="sub">{dayLabel(value)}{hint ? `, ${hint.toLowerCase()}` : ""}</span>{/if}
</label>

<style>
  .wd { display: flex; flex-direction: column; gap: 6px; }
  .inline { flex-direction: row; align-items: center; gap: 10px; }
  .label { color: var(--muted); font-size: 0.9rem; }
  input { width: 11.5rem; min-height: 48px; border-radius: 16px; font-variant-numeric: tabular-nums; cursor: pointer; }
  .sub { color: var(--muted); font-size: 0.9rem; }
</style>
