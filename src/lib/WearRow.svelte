<script lang="ts">
  // A task, or a part with its most worn task: name, a line under it, how much was used, a bar.
  // Tap opens it; "Done" logs the task as done today.
  import { wearOf } from "./bikeMap";
  import { barPct, type TaskView } from "./wear";

  let { name, sub, amount = "", task = null, depth = 0, busy = false, onclick, ondone }: {
    name: string; sub: string; amount?: string; task?: TaskView | null;
    /** A part inside another one is indented. */
    depth?: number;
    busy?: boolean; onclick: () => void; ondone?: () => void;
  } = $props();
</script>

<div class="wear" style:margin-left={`${Math.min(depth, 4) * 28}px`}>
  <button class="open" {onclick}>
    <span class="top"><b>{name}</b><b class="n">{amount}</b></span>
    <span class="muted">{sub}</span>
    {#if task && task.status !== "inactive"}<span class="bar"><i class:due={wearOf(task) === "due"} style:width={`${barPct(task.progress)}%`}></i></span>{/if}
  </button>
  {#if ondone}<button class="done" disabled={busy} onclick={ondone} title="Log it as done today">Done</button>{/if}
</div>

<style>
  .wear { display: flex; align-items: center; border-radius: 20px; background: var(--low); }
  .open { flex: 1; min-width: 0; min-height: 68px; display: grid; align-content: center; gap: 2px; padding: 12px 18px; border-radius: 20px; background: transparent; text-align: left; font-weight: 400; }
  .top { display: flex; justify-content: space-between; gap: 16px; }
  b { font-weight: 600; overflow-wrap: anywhere; }
  .n { flex: none; font-variant-numeric: tabular-nums; }
  .muted { font-size: 0.92rem; }
  .bar { height: 8px; margin-top: 8px; border-radius: 4px; background: var(--highest); overflow: hidden; }
  .bar i { display: block; height: 100%; border-radius: 4px; background: var(--primary); }
  .bar i.due { background: var(--warn); }
  .done { flex: none; min-height: 44px; margin-right: 14px; padding: 0 20px; background: var(--secondary-container); color: var(--on-secondary-container); font-weight: 600; }
</style>
