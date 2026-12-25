<script lang="ts">
  // The review of a finished training block: its load per week against the plan, what changed, and
  // what the plan holds next. Opens on the last one; the arrows go to the others.
  import { onMount } from "svelte";
  import { blockReviews, blockSpan, blockTitle, nextText, type BlockReview } from "../lib/blocks";
  import { durationLabel, shortDate } from "../lib/dashboardView";
  import Icon from "../lib/Icon.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import { PHASE_LABELS } from "../lib/plan";
  import { back, reset } from "../lib/stores/router.svelte";

  let all = $state.raw<BlockReview[] | null>(null);
  let at = $state(0);
  let error = $state<string | null>(null);
  const b = $derived(all?.[at] ?? null);
  const top = $derived(Math.max(1, ...(b?.weeks.flatMap((w) => [w.tss, w.plannedTss]) ?? [])));
  const next = $derived(b && at === (all?.length ?? 0) - 1 ? nextText(b.next) : null);

  interface Row { label: string; before: string; after: string }
  const rows = $derived.by((): Row[] => {
    if (!b) return [];
    const w = (v: number) => `${Math.round(v)} W`;
    return [
      { label: "Fitness", before: String(Math.round(b.fitness.before)), after: String(Math.round(b.fitness.after)) },
      ...(b.aerobic ? [{ label: `At ${b.aerobic.bpm} bpm ${b.aerobic.indoors ? "indoors" : "outdoors"}`, before: w(b.aerobic.before), after: w(b.aerobic.after) }] : []),
      ...b.bests.map((x) => ({ label: `Best ${durationLabel(x.durationS)}`, before: w(x.before), after: w(x.after) })),
    ];
  });

  onMount(() => {
    blockReviews().then((r) => { all = r; at = Math.max(0, r.length - 1); }).catch((e) => (error = String(e)));
  });
</script>

<PageHead title={b ? blockTitle(b) : "Training block"} sub={b ? blockSpan(b) : ""} back="Back" onback={() => { if (!back()) reset("dashboard"); }}>
  {#snippet actions()}
    {#if all && all.length > 1}
      <button class="turn" aria-label="The block before" disabled={at === 0} onclick={() => at--}><Icon name="left" size={20} /></button>
      <button class="turn" aria-label="The next block" disabled={at === all.length - 1} onclick={() => at++}><Icon name="chevron" size={20} /></button>
    {/if}
  {/snippet}
</PageHead>

{#if error}<p class="error">{error}</p>
{:else if !all}<p class="muted">Loading…</p>
{:else if !b}<section class="card"><p>No finished block yet. The first review comes at the end of the first recovery week of your plan.</p></section>
{:else}
  <div class="page">
    <p class="headline">{b.headline}</p>
    <section class="card">
      <h2>Load per week</h2>
      <p class="muted">TSS ridden. The mark is the plan.</p>
      <ol>
        {#each b.weeks as w (w.start)}
          <li>
            <span class="date">{shortDate(w.start)}<small>{PHASE_LABELS[w.phase]}</small></span>
            <span class="bar" aria-hidden="true"><i style:width="{(w.tss / top) * 100}%"></i><u style:left="{(w.plannedTss / top) * 100}%"></u></span>
            <span class="tss"><b>{Math.round(w.tss)}</b><small>of {Math.round(w.plannedTss)}</small></span>
          </li>
        {/each}
      </ol>
    </section>
    <section class="card">
      <h2>What changed</h2>
      <table>
        <thead><tr><td></td><th scope="col">Before</th><th scope="col">{b.bests.length ? "In the block" : "After"}</th></tr></thead>
        <tbody>{#each rows as r (r.label)}<tr><th scope="row">{r.label}</th><td>{r.before}</td><td><b>{r.after}</b></td></tr>{/each}</tbody>
      </table>
      {#if b.bests.length}<p class="muted">Best powers before are those of the 90 days before the block.</p>{/if}
    </section>
    {#if next}<section class="card"><h2>Next in the plan</h2><p>{next}</p></section>{/if}
  </div>
{/if}

<style>
  p { margin: 0; }
  .page { display: grid; gap: 12px; max-width: 720px; }
  .headline { margin: 4px 0 12px; font-size: 1.6rem; line-height: 1.25; font-weight: 700; letter-spacing: -0.01em; text-wrap: balance; }
  .turn { display: grid; place-items: center; width: 48px; padding: 0; }
  h2 { margin: 0 0 4px; font-size: 1.06rem; }
  .muted { font-size: 0.88rem; }
  ol { margin: 10px 0 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  li { display: grid; grid-template-columns: 4.6rem minmax(0, 1fr) 4rem; gap: 14px; align-items: center; min-height: 52px; }
  .date, .tss { display: grid; line-height: 1.25; }
  .tss { text-align: right; }
  small { color: var(--muted); font-size: 0.82rem; }
  .bar { position: relative; height: 18px; border-radius: 9px; background: var(--high); }
  .bar i { display: block; height: 100%; border-radius: 9px; background: var(--primary); }
  .bar u { position: absolute; top: -4px; bottom: -4px; width: 3px; margin-left: -1.5px; border-radius: 2px; background: var(--now); }
  table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  th, td { padding: 8px 0 8px 10px; text-align: right; font-weight: 400; }
  thead th { color: var(--muted); font-size: 0.88rem; }
  tbody th { padding-left: 0; text-align: left; }
  td b { font-size: 1.06rem; }
  table + .muted { margin-top: 8px; }
</style>
