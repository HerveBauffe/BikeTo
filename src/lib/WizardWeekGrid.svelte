<script lang="ts">
  // The usual week (D-34): one row per weekday, riding or not (availability, D-53) and the time
  // there is (no indoor or outdoor, D-46). With `previous` (the grid in force) a changed day says
  // what it was. The parent owns the grid.
  import TimeStepper from "./TimeStepper.svelte";
  import Toggle from "./Toggle.svelte";
  import type { DaySlot } from "./plan";
  import { RIDE_MIN } from "./planWizard";
  import { slotText } from "./weekPlanner";

  let { grid, onchange, previous = null }: { grid: DaySlot[]; onchange: (g: DaySlot[]) => void; previous?: DaySlot[] | null } = $props();

  const NAMES = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
  const set = (i: number, d: DaySlot) => onchange(grid.map((x, k) => (k === i ? d : x)));
  const was = (i: number) => (previous && slotText(previous[i]) !== slotText(grid[i]) ? `Now ${slotText(previous[i]).toLowerCase()}` : "");
</script>

<div class="days">
  {#each grid as d, i (i)}
    <div class="day">
      <div class="on"><Toggle leading label={NAMES[i]} hint={was(i)} checked={d.ride}
        onchange={(ride) => set(i, ride ? { ...d, ride, minutes: Math.max(RIDE_MIN, d.minutes) } : { ...d, ride })} /></div>
      {#if d.ride}<TimeStepper slot={d} label={`Time on ${NAMES[i]}`} onchange={(s) => set(i, s)} />{:else}<span class="off">Off</span>{/if}
    </div>
  {/each}
</div>

<style>
  .days { display: flex; flex-direction: column; gap: 3px; border-radius: 24px; overflow: hidden; }
  .day { display: flex; align-items: center; min-height: 60px; padding: 0 14px 0 12px; border-radius: 6px; background: var(--low); }
  .on { flex: 1; min-width: 0; font-weight: 600; }
  .on :global(small) { font-weight: 400; }
  .off { padding-right: 14px; color: var(--muted); }
</style>
