<script lang="ts">
  // One horizontal, scrollable row of workout cards (Library sections). Round ‹ › buttons page the
  // row for touch/mouse (the cards keep native Tab focus, kept clear of the fade by
  // `scroll-padding-inline`). Reports whether the row overflows (`onoverflow`), for "Show all".
  import type { WorkoutSummary } from "./library";
  import WorkoutCard from "./WorkoutCard.svelte";

  let { items, onopen, onoverflow, selecting = false, selected }: {
    items: WorkoutSummary[];
    onopen: (id: string) => void;
    onoverflow?: (overflows: boolean) => void;
    /** Select mode: cards toggle their selection (`onopen` gets the id either way). */
    selecting?: boolean;
    selected?: ReadonlySet<string>;
  } = $props();

  let row: HTMLDivElement;
  let canLeft = $state(false);
  let canRight = $state(false);

  function update() {
    if (!row) return;
    canLeft = row.scrollLeft > 2;
    canRight = row.scrollLeft + row.clientWidth < row.scrollWidth - 2;
    onoverflow?.(row.scrollWidth > row.clientWidth + 2);
  }

  $effect(() => {
    void items.length;
    const ro = new ResizeObserver(update);
    ro.observe(row);
    update();
    return () => ro.disconnect();
  });

  const page = (dir: 1 | -1) => row.scrollBy({ left: dir * row.clientWidth * 0.8, behavior: "smooth" });
</script>

<div class="wrap">
  <div class="row" class:fade-r={canRight} class:fade-l={canLeft} bind:this={row} onscroll={update}>
    {#each items as w (w.id)}
      <div class="cell"><WorkoutCard {w} onopen={() => onopen(w.id)} {selecting} selected={selected?.has(w.id) ?? false} /></div>
    {/each}
  </div>
  {#if canLeft}
    <button class="arrow left" tabindex="-1" aria-label="Scroll left" onclick={() => page(-1)}>‹</button>
  {/if}
  {#if canRight}
    <button class="arrow right" tabindex="-1" aria-label="Scroll right" onclick={() => page(1)}>›</button>
  {/if}
</div>

<style>
  .wrap { position: relative; }
  .row {
    display: flex; gap: 12px; overflow-x: auto; overscroll-behavior-x: contain;
    /* room for the focus outline, which the scroll box would clip */
    padding: 3px; margin: -3px;
    scroll-padding-inline: 4.5rem; scrollbar-width: none;
    --fade: 4rem;
  }
  .row::-webkit-scrollbar { display: none; }
  .row.fade-r { mask-image: linear-gradient(to right, #000 calc(100% - var(--fade)), transparent); }
  .row.fade-l { mask-image: linear-gradient(to left, #000 calc(100% - var(--fade)), transparent); }
  .row.fade-l.fade-r {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade), #000 calc(100% - var(--fade)), transparent);
  }
  .cell { flex: 0 0 clamp(220px, 21.5vw, 272px); }
  .arrow {
    position: absolute; top: 50%; transform: translateY(-50%);
    width: 2.6rem; height: 2.6rem; padding: 0; border-radius: 50%;
    display: grid; place-items: center; font-size: 1.5rem; line-height: 1;
    background: color-mix(in srgb, var(--high) 92%, transparent); color: var(--text);
    border: 1px solid color-mix(in srgb, var(--muted) 35%, transparent);
    box-shadow: 0 2px 10px rgb(0 0 0 / 0.35);
  }
  .arrow.left { left: -0.4rem; }
  .arrow.right { right: -0.4rem; }
</style>
