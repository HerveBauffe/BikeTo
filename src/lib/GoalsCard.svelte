<script lang="ts">
  // The rider's goals on Today (D-68): how far along each one is, by period. Being ahead or behind is
  // left out until asked for, and forgotten when leaving: a reminder of the goal, not a verdict.
  import type { Day, GoalProgress } from "./analytics";
  import { goalGroups } from "./goals";
  import type { Units } from "./settings";

  let { goals, today, units, onedit }: { goals: GoalProgress[]; today: Day; units: Units; onedit: () => void } = $props();

  let paced = $state(false);
  const groups = $derived(goalGroups(goals, today, units));
</script>

<section aria-label="Goals">
  <div class="sect"><h2>Goals</h2><button class="edit" onclick={onedit}>Edit</button></div>
  <div class="card">
    {#each groups as g (g.period)}
      <h3>{g.title}</h3>
      {#each g.goals as v (v.kind)}
        <div class="goal">
          <div class="line"><span>{v.label}</span><span><b>{v.done}</b> <span class="muted">of {v.target}</span></span></div>
          <div class="track" role="progressbar" aria-label="{v.label}, {g.title}" aria-valuenow={Math.round(v.pct)} aria-valuemin="0" aria-valuemax="100">
            <i style:width="{v.pct}%"></i>
            {#if paced && v.pace && !v.reached}<span class="even" style:left="{v.pace.at}%"></span>{/if}
          </div>
          {#if paced && v.pace}<p class="muted">{v.pace.text}</p>{/if}
        </div>
      {/each}
    {/each}
    {#if groups.some((g) => g.goals.some((v) => v.pace))}
      <button class="ask" aria-expanded={paced} onclick={() => (paced = !paced)}>{paced ? "Hide pace" : "Am I on pace?"}</button>
      {#if paced}<p class="muted how">The mark is where the same amount every day would be.</p>{/if}
    {/if}
  </div>
</section>

<style>
  .sect { display: flex; align-items: center; justify-content: space-between; min-height: 48px; margin: 18px 0 8px; }
  h2 { margin: 0; font-size: 1.06rem; }
  .edit { min-height: 48px; padding: 0 14px; background: transparent; color: var(--primary); font-weight: 600; }
  .card { display: flex; flex-direction: column; gap: 14px; padding: 18px 20px; }
  h3 { margin: 0 0 -4px; color: var(--muted); font-size: 0.88rem; font-weight: 600; }
  .goal ~ h3 { margin-top: 8px; }
  .line { display: flex; justify-content: space-between; gap: 12px; margin-bottom: 7px; font-variant-numeric: tabular-nums; }
  .line b { font-weight: 700; }
  .track { position: relative; height: 8px; border-radius: 4px; background: var(--highest); }
  .track i { display: block; height: 100%; border-radius: 4px; background: var(--primary); }
  .even { position: absolute; top: -4px; width: 4px; height: 16px; margin-left: -2px; border-radius: 2px; background: var(--now); box-shadow: 0 0 0 2px var(--low); }
  p { margin: 8px 0 0; font-size: 0.88rem; }
  .ask { align-self: flex-start; min-height: 44px; margin: 2px 0 -6px -14px; padding: 0 14px; background: transparent; color: var(--primary); font-weight: 600; }
  .how { margin: 0; }
</style>
