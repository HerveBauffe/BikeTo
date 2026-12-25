<script lang="ts">
  // The power curve of two periods (all time and the last 90 days until others are picked). The
  // pickers carry the colours of their lines.
  import { dayOf, type CpModel, type CurvePoint } from "./analytics";
  import type { BlockReview } from "./blocks";
  import { periods, powerCurvePeriod } from "./curvePeriods";
  import PowerCurveChart from "./PowerCurveChart.svelte";

  let { all, recent, cp, years, blocks }: {
    /** Best ever and of the last 90 days, already there. */
    all: CurvePoint[]; recent: CurvePoint[]; cp: CpModel | null; years: number[]; blocks: BlockReview[];
  } = $props();

  const list = $derived(periods(dayOf(), years, blocks));
  let keys = $state(["all", "90"]);
  let read = $state.raw<Record<string, CurvePoint[]>>({});
  let error = $state<string | null>(null);
  // New rides: read the picked periods again.
  $effect(() => {
    void all;
    read = {};
  });
  const curves = $derived(keys.map((k) => (k === "all" ? all : k === "90" ? recent : read[k] ?? null)));

  $effect(() => {
    let live = true;
    for (const [i, k] of keys.entries()) {
      const p = list.find((x) => x.key === k);
      if (curves[i] || !p) continue;
      powerCurvePeriod(p).then((c) => { if (live) [read, error] = [{ ...read, [k]: c }, null]; }).catch((e) => { if (live) error = String(e); });
    }
    return () => { live = false; };
  });
  const label = (k: string) => list.find((x) => x.key === k)?.label ?? "";
  /** Nothing ridden with power then. */
  const none = $derived(keys.filter((_, i) => curves[i]?.length === 0).map(label));
</script>

<div class="pick">
  {#each keys as k, i (i)}
    <label><i class:second={i === 1}></i>
      <select aria-label={i ? "Compared with" : "Period"} value={k} onchange={(e) => (keys[i] = e.currentTarget.value)}>
        {#each list as p (p.key)}<option value={p.key}>{p.label}</option>{/each}
      </select>
    </label>
  {/each}
</div>
{#if error}<p class="error">{error}</p>{/if}
{#if none.length}<p class="muted">No power then: {none.join(", ")}.</p>{/if}
<PowerCurveChart first={curves[0] ?? []} second={curves[1] ?? []} {cp} />

<style>
  .pick { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; margin: 12px 0 14px; }
  label { position: relative; display: block; min-width: 0; }
  label i { position: absolute; left: 16px; top: calc(50% - 2px); width: 14px; height: 4px; border-radius: 2px; background: var(--primary); pointer-events: none; }
  label i.second { background: var(--series-2); }
  select { width: 100%; min-height: 48px; padding-left: 38px; border-radius: 24px; font-weight: 500; text-overflow: ellipsis; }
  p { margin: 0 0 8px; }
  @media (max-width: 520px) { .pick { grid-template-columns: minmax(0, 1fr); } }
  @media (min-width: 861px) { .pick { max-width: 560px; } }
</style>
