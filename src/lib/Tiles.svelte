<script lang="ts" module>
  export interface Tile { label: string; value: string; unit?: string; sub?: string | null; /** Makes the tile a button, named by `opens`. */ onclick?: () => void; opens?: string }
</script>

<script lang="ts">
  // Connected tiles: a small label over a large figure. A tile can open something.
  import Icon from "./Icon.svelte";
  let { items, label }: { items: Tile[]; label?: string } = $props();
</script>

<dl class="tiles" aria-label={label}>
  {#each items as t (t.label)}
    <div class:opens={t.onclick}><dt>{t.label}</dt><dd><b>{t.value}</b>{#if t.unit}&nbsp;{t.unit}{/if}{#if t.sub}<span>{t.sub}</span>{/if}{#if t.onclick}<button onclick={t.onclick} aria-label={t.opens ?? t.label}><Icon name="chevron" size={18} /></button>{/if}</dd></div>
  {/each}
</dl>

<style>
  .tiles { display: flex; flex-wrap: wrap; gap: 4px; margin: 0; border-radius: 24px; overflow: hidden; }
  .tiles div { flex: 1 1 140px; min-width: 0; padding: 14px 18px; border-radius: 6px; background: var(--low); }
  dt { color: var(--muted); font-size: 0.9rem; }
  dd { margin: 0; color: var(--muted); font-size: 0.9rem; font-variant-numeric: tabular-nums; }
  dd b { font-size: 1.5rem; line-height: 1.3; font-weight: 700; color: var(--text); }
  dd span { display: block; font-size: 0.86rem; }
  .opens { position: relative; }
  /* The whole tile is the button. */
  button { position: absolute; inset: 0; display: flex; justify-content: flex-end; align-items: flex-start; padding: 14px 12px; border-radius: 6px; background: transparent; color: var(--muted); }
  @media (hover: hover) { .opens:hover { background: var(--high); } }
</style>
