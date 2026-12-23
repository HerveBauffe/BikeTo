<script lang="ts">
  // One library card: the name, "1 h 30, 92 TSS", then a large zone-coloured profile. A small star
  // when it is a favorite. The whole card is one button. In select mode (`selecting`) the button
  // toggles the selection instead: a round check badge, accent outline and tint.
  import type { WorkoutSummary } from "./library";
  import { durationText } from "./calendarView";
  import Icon from "./Icon.svelte";
  import WorkoutProfile from "./WorkoutProfile.svelte";

  let { w, onopen, selecting = false, selected = false }: {
    w: WorkoutSummary; onopen: () => void; selecting?: boolean; selected?: boolean;
  } = $props();
</script>

<button class="wcard" class:selected={selecting && selected}
  aria-pressed={selecting ? selected : undefined} onclick={onopen}>
  <span class="top">
    {#if selecting}
      <span class="check" aria-hidden="true">{#if selected}<Icon name="check" size={16} />{/if}</span>
    {/if}
    <span class="name">{w.name}</span>
    {#if w.favorite}<span class="star" role="img" aria-label="Favorite"><Icon name="star" size={20} /></span>{/if}
  </span>
  <span class="meta">{durationText(w.durationS / 60)}, {Math.round(w.tss)} TSS</span>
  <span class="mini"><WorkoutProfile segments={w.segments} durationS={w.durationS} fixedMax={1.3} /></span>
</button>

<style>
  .wcard {
    display: flex; flex-direction: column; align-items: stretch; text-align: left; overflow: hidden;
    background: var(--low); border: 2px solid transparent; border-radius: 28px;
    padding: 16px 16px 0; width: 100%; height: 100%; min-height: 200px; font-weight: 400;
  }
  /* Focused card: the outline hugs it (the global ring sits 3 px outside, clipped by the row). */
  .wcard:focus-visible { outline: 3px solid var(--primary); outline-offset: 0; }
  .top { display: flex; align-items: flex-start; gap: 8px; }
  .name {
    flex: 1; min-width: 0; font-size: 1.1rem; font-weight: 600; line-height: 1.28;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .meta { margin: 3px 0 14px; color: var(--muted); font-variant-numeric: tabular-nums; }
  .mini { display: block; height: 96px; margin-top: auto; }
  .wcard.selected { background: var(--primary-container); color: var(--on-primary-container); border-color: var(--primary); }
  .selected .meta { color: inherit; }
  .wcard.selected:focus-visible { outline-offset: 2px; }
  .check { flex: none; width: 1.5rem; height: 1.5rem; border-radius: 50%; display: grid; place-items: center; border: 2px solid var(--outline); }
  .selected .check { background: var(--primary); border-color: var(--primary); color: var(--on-primary); }
  .star { display: flex; flex: none; color: var(--primary); }
</style>
