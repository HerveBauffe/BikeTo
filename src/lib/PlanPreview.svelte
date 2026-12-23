<script lang="ts">
  // The weeks of a plan as bars of target TSS, coloured by phase. Display only (the plan comes from
  // `plan_preview`).
  import { PHASE_LABELS, type PlanWeek } from "./plan";
  import { PHASE_COLORS, hm, phasesIn, shortDay, weekBars } from "./planWizard";

  let { title, weeks }: { title: string; weeks: PlanWeek[] } = $props();
  const bars = $derived(weekBars(weeks));
</script>

<section class="card" aria-label="Weeks of the plan">
  <div class="top">
    <h3>{title}</h3>
    <div class="legend">{#each phasesIn(weeks) as p (p)}<span><i style:background={PHASE_COLORS[p]}></i>{PHASE_LABELS[p]}</span>{/each}</div>
  </div>
  <div class="bars">
    {#each bars as b (b.index)}
      <div class="col" title={`Week ${b.index}, ${shortDay(b.start)}: ${PHASE_LABELS[b.phase].toLowerCase()}, ${Math.round(b.tss)} TSS, ${hm(b.min)}`}>
        <span class="room"><span class="val">{Math.round(b.tss)}</span><i style:height={`${Math.max(2, b.pct * 0.86)}%`} style:background={PHASE_COLORS[b.phase]}></i></span>
        <small>{b.index}</small>
      </div>
    {/each}
  </div>
  <p class="muted">TSS a week, by week of the plan</p>
</section>

<style>
  .top { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 6px 24px; }
  h3 { margin: 0; font-size: 1.12rem; font-weight: 600; }
  .legend { display: flex; flex-wrap: wrap; gap: 4px 18px; font-size: 0.94rem; }
  .legend span { display: inline-flex; align-items: center; gap: 7px; }
  .legend i { width: 11px; height: 11px; border-radius: 6px; filter: var(--zone-filter); }
  .bars { display: flex; gap: 6px; height: 210px; margin-top: 10px; }
  .col { flex: 1 1 0; min-width: 0; display: flex; flex-direction: column; gap: 6px; text-align: center; font-variant-numeric: tabular-nums; }
  .room { flex: 1; min-height: 0; display: flex; flex-direction: column; justify-content: flex-end; }
  .room i { display: block; border-radius: 9px; filter: var(--zone-filter); }
  .val { font-size: 0.86rem; }
  small { color: var(--muted); font-size: 0.82rem; }
  p { margin: 6px 0 0; font-size: 0.88rem; }
  @media (max-width: 860px) { .bars { gap: 3px; } .val { font-size: 0.68rem; } }
</style>
