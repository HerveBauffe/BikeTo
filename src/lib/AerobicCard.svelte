<script lang="ts">
  // Endurance: the watts at the same easy heart rate, a bar per three months over a year.
  import type { Aerobic } from "./analytics";
  import { aerobicSays, barLabel } from "./aerobic";

  let { data }: { data: Aerobic } = $props();

  /** Height of the tallest bar (px); all start at 0 W. */
  const H = 130;
  const last = $derived(data.bars.length - 1);
  const top = $derived(Math.max(1, ...data.bars.map((b) => b.w ?? 0)));
</script>

<div class="box"><div class="card-in">
<div class="says">
<h2>Endurance</h2>
<p class="hero"><b>{Math.round(data.bars[last].w!)} W</b><span>at an easy {data.bpm} bpm, {data.indoors ? "indoors" : "outdoors"}</span></p>
<p>{aerobicSays(data)}</p>
<p class="muted">Each bar is three months of steady, easy riding{data.indoors ? " indoors; outdoors, wind and hills blur it" : ""}. A few watts up or down from one bar to the next is normal.</p>
</div>
<ol>
  {#each data.bars as b, i (b.to)}
    <li class:now={i === last}>
      <span class="col">
        {#if b.w != null}<b>{Math.round(b.w)} W</b><i style:height="{(b.w / top) * H}px"></i>
        {:else}<span class="none">Too few rides</span>{/if}
      </span>
      <span class="when">{barLabel(last - i).replace(" ", "\u00a0")}</span>
    </li>
  {/each}
</ol>
</div></div>

<style>
  .box { container-type: inline-size; }
  .card-in, .says { display: grid; gap: 14px; align-content: start; }
  h2 { margin: 0; font-size: 1.12rem; font-weight: 600; }
  p { margin: 0; }
  .hero { display: flex; align-items: baseline; flex-wrap: wrap; gap: 0 12px; }
  .hero b { font-size: 2.6rem; line-height: 1.1; font-weight: 800; letter-spacing: -0.02em; }
  .hero span { color: var(--muted); font-weight: 600; }
  ol { display: flex; gap: 12px; margin: 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  li { flex: 1 1 0; min-width: 0; text-align: center; }
  .col { display: flex; flex-direction: column; justify-content: flex-end; height: 160px; }
  .col b { font-size: 0.95rem; }
  .col i { flex: none; width: 100%; max-width: 96px; margin: 4px auto 0; border-radius: 10px; background: color-mix(in srgb, var(--primary) 38%, var(--high)); }
  .now .col i { background: var(--primary); }
  .now .col b { font-size: 1.1rem; }
  .none { padding-bottom: 6px; color: var(--muted); font-size: 0.82rem; line-height: 1.25; }
  .when { display: block; margin-top: 6px; color: var(--muted); font-size: 0.85rem; line-height: 1.25; }
  .now .when { color: var(--text); font-weight: 600; }
  .muted { font-size: 0.88rem; }
  @container (max-width: 480px) { ol { gap: 6px; } .when { font-size: 0.8rem; } }
  /* Room beside the words: the bars go there. */
  @container (min-width: 720px) {
    .card-in { grid-template-columns: minmax(0, 20rem) minmax(0, 1fr); gap: 32px; align-items: end; }
  }
</style>
