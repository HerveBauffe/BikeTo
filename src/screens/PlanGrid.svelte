<script lang="ts">
  // Edit the active plan's week grid mid-plan:
  // the seven days prefilled with the current grid, a "From" date (tomorrow .. the plan's
  // last day), the remaining weeks before and after, then Apply.
  // Mouse and touch first (D-36). The plan is regenerated in Rust (`plan_regrid_preview`,
  // `plan_regrid`); this screen only asks.
  import { onMount } from "svelte";
  import PageHead from "../lib/PageHead.svelte";
  import RestDaysControl from "../lib/RestDaysControl.svelte";
  import WizardDate from "../lib/WizardDate.svelte";
  import WizardWeekGrid from "../lib/WizardWeekGrid.svelte";
  import { dayOf, shiftDay, type Day } from "../lib/analytics";
  import {
    PHASE_LABELS, gridOn, gridTotals, planContext, planLastDay, planRegrid, planRegridPreview, regridTotals,
    type DaySlot, type Plan, type RegridWeek,
  } from "../lib/plan";
  import { gridProblem, hm } from "../lib/planWizard";
  import { back, go } from "../lib/stores/router.svelte";

  const today = dayOf();
  const tomorrow = shiftDay(today, 1);

  /** First allowed day. */
  const minFrom: Day = tomorrow;
  let plan = $state<Plan | null>(null);
  let ready = $state(false);
  let loadError = $state<string | null>(null);
  let grid = $state<DaySlot[]>([]);
  let restDays = $state<number | null>(null);
  let from = $state<Day>(tomorrow);

  let preview = $state<RegridWeek[] | null>(null);
  let previewError = $state<string | null>(null);
  let previewing = $state(false);
  let applying = $state(false);
  let applyError = $state<string | null>(null);

  const last = $derived(plan ? planLastDay(plan) : tomorrow);
  const ended = $derived(!!plan && last < minFrom);
  const previous = $derived(plan ? gridOn(plan, from) : null);
  const problem = $derived(grid.length ? gridProblem(grid) : null);
  const totals = $derived(preview ? regridTotals(preview) : null);
  /** The biggest week, now or new: the full bar. */
  const top = $derived(Math.max(1, ...(preview ?? []).flatMap((w) => [w.beforeTss, w.afterTss])));
  const unchanged = $derived(
    !!previous && !!plan && JSON.stringify(previous) === JSON.stringify(grid) && (plan.request.restDays ?? null) === restDays,
  );

  onMount(() => {
    planContext()
      .then((c) => {
        plan = c.activePlan;
        if (plan) {
          grid = plan.request.grid.map((d) => ({ ...d }));
          restDays = plan.request.restDays ?? null;
          const end = planLastDay(plan);
          if (from > end) from = end;
        }
      })
      .catch((e) => (loadError = String(e)))
      .finally(() => (ready = true));
  });

  // Preview, debounced; stale answers are dropped.
  let seq = 0;
  $effect(() => {
    const p = plan;
    const g = $state.snapshot(grid) as DaySlot[];
    const f = from;
    const rd = restDays;
    if (!p || ended || !g.length || gridProblem(g)) {
      preview = null;
      return;
    }
    const id = ++seq;
    previewing = true;
    const t = setTimeout(async () => {
      try {
        const r = await planRegridPreview(p.id, g, rd, f);
        if (id === seq) {
          preview = r;
          previewError = null;
        }
      } catch (e) {
        if (id === seq) {
          preview = null;
          previewError = String(e);
        }
      }
      if (id === seq) previewing = false;
    }, 250);
    return () => clearTimeout(t);
  });

  function cancel() {
    if (!back()) go("calendar", true);
  }

  async function apply() {
    if (!plan || applying) return;
    applying = true;
    applyError = null;
    try {
      await planRegrid(plan.id, $state.snapshot(grid) as DaySlot[], restDays, from);
      cancel(); // the Calendar reloads when it mounts
    } catch (e) {
      applyError = `Your usual week was not changed: ${e}`;
    }
    applying = false;
  }
</script>

<PageHead title="My usual week" sub={ready && plan && !ended ? `${hm(gridTotals(grid).minutes)} available. Sessions you moved, skipped or added stay.` : ""} onback={cancel}>
  {#snippet actions()}
    {#if plan && !ended}
      <WizardDate inline label="From" value={from} min={minFrom} max={last} onchange={(d) => (from = d)} />
      <button class="primary" disabled={applying || previewing || !preview || !!problem || !!previewError || unchanged} onclick={apply}>{applying ? "Applying…" : "Apply"}</button>
    {/if}
  {/snippet}
</PageHead>

{#if !ready}
  <p class="muted">Loading…</p>
{:else if loadError}
  <p class="error">{loadError}</p>
{:else if !plan}
  <p class="muted">There is no active plan.</p>
{:else if ended}
  <p class="muted">This plan has ended, so there is nothing left to change.</p>
{:else}
  {#if applyError}<p class="error">{applyError}</p>{/if}
  <div class="cols">
    <div class="side">
      <WizardWeekGrid {grid} onchange={(g) => (grid = g)} {previous} />
      <RestDaysControl request={{ ...plan.request, grid }} value={restDays} onchange={(v) => (restDays = v)} />
    </div>
    <section class="card" aria-label="What changes" aria-busy={previewing}>
      <div class="top"><h2>What changes</h2><span class="key"><i class="now"></i>Now</span><span class="key"><i></i>New</span></div>
      {#if problem ?? previewError}
        <p class="error">{problem ?? previewError}</p>
      {:else if preview && totals}
        {#if unchanged}<p class="muted">Nothing yet: this is your week as it is now.</p>{/if}
        <ul class:stale={previewing}>
          {#each preview as w (w.index)}
            {@const d = Math.round(w.afterTss) - Math.round(w.beforeTss)}
            <li title={`${hm(w.beforeMin)} now, ${hm(w.afterMin)} new`}>
              <span class="wk"><b>Week {w.index}</b><span>{PHASE_LABELS[w.phase]}</span></span>
              <span class="bars" aria-hidden="true"><i class="now" style:width={`${(w.beforeTss / top) * 100}%`}></i><i style:width={`${(w.afterTss / top) * 100}%`}></i></span>
              <span class="tss"><b>{Math.round(w.afterTss)}</b> TSS</span>
              <span class="diff" class:none={d === 0}>{d === 0 ? "±0" : d > 0 ? `+${d}` : `−${-d}`}</span>
            </li>
          {/each}
        </ul>
        <p class="sum">In all, {Math.round(totals.afterTss)} TSS and {hm(totals.afterMin)}. Now {Math.round(totals.beforeTss)} TSS and {hm(totals.beforeMin)}.</p>
      {:else}
        <p class="muted">Working it out…</p>
      {/if}
    </section>
  </div>
{/if}

<style>
  .cols { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.15fr); gap: 16px; align-items: start; }
  .side { display: flex; flex-direction: column; gap: 10px; }
  .top { display: flex; align-items: center; gap: 18px; margin-bottom: 10px; }
  h2 { margin: 0 auto 0 0; font-size: 1.12rem; }
  .key { display: inline-flex; align-items: center; gap: 7px; font-size: 0.94rem; }
  .key i { width: 16px; height: 8px; border-radius: 4px; background: var(--primary); }
  ul { margin: 0; padding: 0; list-style: none; transition: opacity 0.15s; }
  ul.stale { opacity: 0.6; }
  li { display: flex; align-items: center; gap: 14px; min-height: 52px; font-variant-numeric: tabular-nums; }
  .wk { flex: 0 0 84px; display: flex; flex-direction: column; line-height: 1.25; }
  .wk b { font-weight: 600; }
  .wk span { color: var(--muted); font-size: 0.86rem; }
  .bars { flex: 1; display: flex; flex-direction: column; gap: 3px; }
  .bars i { height: 8px; border-radius: 4px; background: var(--primary); }
  i.now { background: color-mix(in srgb, var(--primary) 45%, var(--low)) !important; }
  .tss { flex: 0 0 82px; text-align: right; color: var(--muted); }
  .tss b { color: var(--text); font-size: 1.12rem; }
  .diff { flex: 0 0 42px; text-align: right; color: var(--primary); font-weight: 600; }
  .diff.none { color: var(--muted); }
  .sum { margin: 10px 0 0; color: var(--muted); font-size: 0.94rem; }
  @media (max-width: 860px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
