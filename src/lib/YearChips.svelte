<script lang="ts">
  // The years of the Totals charts, with their colours: tap a year to show or hide it.
  let { years, colors, shown, ontoggle }: {
    years: number[];
    colors: Record<number, string>;
    shown: (year: number) => boolean;
    ontoggle: (year: number) => void;
  } = $props();
</script>

{#if years.length > 1}
  <div class="chips" role="group" aria-label="Years shown">
    {#each years as y (y)}
      <button aria-pressed={shown(y)} onclick={() => ontoggle(y)}>
        <i style:background={colors[y]}></i>{y}
      </button>
    {/each}
  </div>
{/if}

<style>
  .chips { display: flex; flex-wrap: wrap; gap: 0.35rem; }
  button { display: inline-flex; align-items: center; gap: 0.45rem; min-height: 44px; padding: 0.3rem 0.8rem; border-radius: 999px; font-size: 0.85rem; font-variant-numeric: tabular-nums; }
  i { width: 12px; height: 12px; border-radius: 4px; }
  button[aria-pressed="false"] { color: var(--muted); background: transparent; border-color: var(--line); }
  button[aria-pressed="false"] i { opacity: 0.35; }
</style>
