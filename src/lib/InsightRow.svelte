<script lang="ts">
  // One load metric (D-57): a row that opens to explain itself. The parent keeps only one open.
  import type { Insight, Status } from "./analytics";
  import Icon from "./Icon.svelte";
  import InsightBody from "./InsightBody.svelte";
  import { insightCopy, insightValue } from "./insights";

  let { insight, open, ontoggle }: { insight: Insight; open: boolean; ontoggle: () => void } = $props();

  const COLOR: Record<Status, string> = { low: "var(--muted)", good: "var(--primary)", caution: "var(--warn)", high: "var(--bad)" };
  const id = $props.id();
  const copy = $derived(insightCopy(insight));
</script>

<div class="row" class:open>
  <button type="button" aria-expanded={open} aria-controls={id} onclick={ontoggle}>
    <span class="name">{copy.name}</span>
    {#if copy.pill}<span class="pill" style:color={insight.status ? COLOR[insight.status] : null}>{copy.pill}</span>{/if}
    <b>{insightValue(insight)}</b>
    <span class="chev"><Icon name="chevron" size={20} /></span>
  </button>
  <div {id} class="more" hidden={!open}><InsightBody {insight} /></div>
</div>

<style>
  .row { border-radius: 8px; background: var(--mid); }
  .row:first-child { border-top-left-radius: 20px; border-top-right-radius: 20px; }
  .row:last-child { border-bottom-left-radius: 20px; border-bottom-right-radius: 20px; }
  button { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 56px; padding: 8px 14px 8px 18px; background: transparent; border-radius: inherit; text-align: left; }
  .name { flex: 1; min-width: 0; }
  .pill { font-size: 0.88rem; font-weight: 600; white-space: nowrap; }
  b { min-width: 5.4rem; text-align: right; font-weight: 700; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .chev { display: flex; color: var(--muted); transition: transform 0.15s; }
  .open .chev { transform: rotate(90deg); }
  .more { padding: 2px 18px 14px; }
  @media (prefers-reduced-motion: reduce) { .chev { transition: none; } }
</style>
