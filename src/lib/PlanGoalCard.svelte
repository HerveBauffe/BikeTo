<script lang="ts">
  // One goal of the plan wizard: label, hint and how the goal shares out the hard riding (Z3 to
  // Z6, `plan_goal_focus`) as a bar in the zone colours. A radio button.
  import type { GoalFocus } from "./plan";
  import Icon from "./Icon.svelte";
  import { focusSegments } from "./planWizard";

  let {
    label,
    hint,
    focus,
    selected,
    onpick,
  }: { label: string; hint: string; focus: GoalFocus | null; selected: boolean; onpick: () => void } = $props();

  const segs = $derived(focus ? focusSegments(focus) : []);
</script>

<button class="goal" role="radio" aria-checked={selected} class:on={selected} onclick={onpick}>
  <span class="top"><b>{label}</b>{#if selected}<Icon name="check" size={20} />{/if}</span>
  <span class="hint">{hint}</span>
  <span class="bar" role="img" aria-label={`Hard riding: ${segs.map((s) => s.label).join(", ")}`}>
    {#each segs as s (s.zone)}<i style:flex-grow={s.pct} style:background={s.color} title={s.label}></i>{/each}
  </span>
</button>

<style>
  .goal { display: flex; flex-direction: column; align-items: stretch; gap: 4px; min-height: 164px; padding: 20px 22px; border-radius: 26px; background: var(--low); text-align: left; }
  .goal.on { background: var(--primary-container); color: var(--on-primary-container); }
  .top { display: flex; justify-content: space-between; gap: 8px; }
  .on .top :global(svg) { color: var(--primary); }
  b { font-size: 1.18rem; font-weight: 700; }
  .hint { color: var(--muted); font-size: 0.94rem; font-weight: 400; }
  .on .hint { color: inherit; }
  .bar { display: flex; gap: 3px; height: 13px; margin-top: auto; filter: var(--zone-filter); }
  .bar i { flex-basis: 0; min-width: 4px; border-radius: 5px; }
</style>
