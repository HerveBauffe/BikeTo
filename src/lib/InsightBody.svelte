<script lang="ts">
  // What a load metric means, where its value stands on its range, and what to do about it (D-57).
  import type { Insight, Status } from "./analytics";
  import { GAUGE, gaugePct, gaugePos, insightCopy } from "./insights";

  let { insight, gauge = true }: { insight: Insight; gauge?: boolean } = $props();

  const COLOR: Record<Status, string> = { low: "var(--outline)", good: "var(--primary)", caution: "var(--warn)", high: "var(--bad)" };
  const copy = $derived(insightCopy(insight));
  const pos = $derived(gaugePos(insight));
  const bands = $derived.by(() => {
    let from = 0;
    return GAUGE[insight.metric].bands.map((b) => {
      const to = gaugePct(insight.metric, b.to);
      const width = to - from;
      from = to;
      return { width, status: b.status };
    });
  });
</script>

<div class="body" style:--status={insight.status && insight.status !== "low" ? COLOR[insight.status] : "var(--text)"}>
  <p>{copy.meaning}</p>
  {#if gauge}<div class="gauge" aria-hidden="true">
    {#each bands as b (b.status)}
      <i class:here={b.status === insight.status} style:width={`${b.width}%`} style:background={COLOR[b.status]}></i>
    {/each}
    {#if pos != null}<span class="marker" style:left={`${pos}%`}></span>{/if}
  </div>{/if}
  <p class="muted small">{copy.range}{#if copy.own}{" "}<span class="own">({copy.own})</span>{/if}</p>
  {#if copy.verdict}<p class="verdict" class:muted={!insight.status}>{copy.verdict}</p>{/if}
  {#if copy.advice}<p>{copy.advice}</p>{/if}
</div>

<style>
  .body { max-width: 40rem; }
  p { margin: 0 0 6px; }
  .small { font-size: 0.88rem; }
  .own { white-space: nowrap; font-variant-numeric: tabular-nums; }
  .verdict { color: var(--status); font-weight: 600; }
  .gauge { position: relative; display: flex; gap: 3px; height: 12px; margin: 14px 0 12px; }
  .gauge i { border-radius: 3px; opacity: 0.35; min-width: 0; }
  .gauge i.here { opacity: 1; }
  .gauge i:first-child { border-radius: 6px 3px 3px 6px; }
  .gauge i:nth-last-child(1 of i) { border-radius: 3px 6px 6px 3px; }
  .marker { position: absolute; top: -6px; width: 6px; height: 24px; margin-left: -3px; border-radius: 3px; background: var(--now); box-shadow: 0 0 0 3px var(--low); }
</style>
