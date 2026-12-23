<script lang="ts">
  // Zwift Ride button remap for the ride, over a draft (Settings saves it at once).
  // Click a row to cycle its action, or use ‹ ›. Changed rows are highlighted and show the saved
  // action. The controller keeps using the saved mapping until Settings validates and saves.
  import type { Action } from "./input";
  import type { Button } from "./devices";
  import { BUTTONS, REQUIRED, actionLabel, cycleAction, type ButtonTable } from "./settings";

  let {
    table,
    saved,
    onchange,
  }: { table: ButtonTable; saved: ButtonTable; onchange: (b: Button, a: Action | null) => void } = $props();

  const cur = (b: Button) => table[b] ?? null;
  const cycle = (b: Button, dir: 1 | -1) => onchange(b, cycleAction(cur(b), dir));
  const required = new Set<Action>(REQUIRED);
</script>

<div class="map">
  {#each BUTTONS as b (b.button)}
    {@const a = cur(b.button)}
    {@const was = saved[b.button] ?? null}
    {@const changed = a !== was}
    <div class="row" class:changed>
      <span class="btn"><b>{b.label}</b><small class="muted">{b.where}</small></span>
      <span class="choice">
        <button aria-label="{b.label}: previous action" onclick={() => cycle(b.button, -1)}>‹</button>
        <span class="action" class:none={!a}>
          <span>{actionLabel(a)}{#if a && required.has(a)}<span class="req" title="Required">•</span>{/if}</span>
          {#if changed}<small class="was">was {actionLabel(was)}</small>{/if}
        </span>
        <button aria-label="{b.label}: next action" onclick={() => cycle(b.button, 1)}>›</button>
      </span>
    </div>
  {/each}
</div>

<style>
  .map { display: flex; flex-direction: column; }
  .row {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    padding: 0.4rem 0.25rem; border-radius: 10px; border-top: 1px solid var(--high);
  }
  .row:first-child { border-top: none; }
  .row.changed { background: color-mix(in srgb, var(--primary) 12%, transparent); }
  .btn { display: flex; flex-direction: column; }
  .btn small { font-size: 0.75rem; }
  .choice { display: flex; align-items: center; gap: 0.35rem; }
  .choice button { padding: 0.25rem 0.6rem; background: transparent; color: var(--muted); }
  .action { min-width: 13rem; text-align: center; font-variant-numeric: tabular-nums; display: flex; flex-direction: column; align-items: center; }
  .action.none { color: var(--muted); }
  .changed .action { color: var(--primary); font-weight: 600; }
  .was { font-size: 0.72rem; color: var(--muted); font-weight: 400; }
  .req { color: var(--primary); margin-left: 0.3rem; }
</style>
