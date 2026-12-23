<script lang="ts">
  // The time of a ride day: 15-minute steps between 30 min and 6 h, or typed ("1 h 30", "1:30",
  // "90"). On one line, or stacked for a narrow card. The parent owns the slot.
  import Icon from "./Icon.svelte";
  import type { DaySlot } from "./plan";
  import { hm, parseHm, setRide, stepRide } from "./planWizard";

  let { slot, label, stacked = false, onchange }: { slot: DaySlot; label: string; stacked?: boolean; onchange: (s: DaySlot) => void } = $props();

  const step = (dir: 1 | -1) => onchange({ ...slot, minutes: stepRide(slot.minutes, dir) });
  function typed(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const v = parseHm(el.value);
    if (v != null) onchange({ ...slot, minutes: setRide(v, slot.minutes) });
    el.value = hm(slot.minutes);
  }
</script>

<div class="time" class:stacked role="group" aria-label={label}>
  <button aria-label="Less time" onclick={() => step(-1)}><Icon name="minus" size={18} /></button>
  <input type="text" aria-label="Time" value={hm(slot.minutes)} onchange={typed} onfocus={(e) => e.currentTarget.select()} />
  <button aria-label="More time" onclick={() => step(1)}><Icon name="plus" size={18} /></button>
</div>

<style>
  .time { display: flex; align-items: center; justify-content: center; gap: 4px; }
  button { display: grid; place-items: center; flex: none; width: 44px; height: 44px; padding: 0; }
  input { width: 5.4rem; padding: 6px 0; border-radius: 10px; background: transparent; color: inherit; text-align: center; font-size: 1.15rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  .stacked { display: grid; grid-template-columns: auto auto; gap: 4px 6px; padding: 10px 6px 12px; border-radius: 20px; background: var(--highest); color: inherit; }
  .stacked input { grid-column: 1 / -1; grid-row: 1; justify-self: center; width: 6rem; font-size: 1.3rem; }
  .stacked button { background: var(--bg); }
</style>
