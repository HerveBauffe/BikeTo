<script lang="ts">
  // One value per row: a title, a muted line, an optional (i), and a big number with its unit
  // between − and +. The number is underlined: tap it to type. The parent owns the value and
  // validates it in `onchange` (a typed value, or a step, both land there).
  import type { Snippet } from "svelte";
  import InfoTip from "./InfoTip.svelte";

  let {
    title, desc = "", info, value = $bindable<number | null>(null), unit = "", min, max, step = 1, start,
    onchange, onkeydown, dataKey, disabled = false, hero = false,
  }: {
    title: string;
    desc?: string;
    info?: Snippet;
    value: number | null;
    unit?: string;
    min: number;
    max: number;
    step?: number;
    /** Where + lands from an empty field (else `min`). */
    start?: number;
    onchange: () => void;
    onkeydown?: (e: KeyboardEvent) => void;
    /** Marks the field so the page can return focus to it (`data-thr`). */
    dataKey?: string;
    disabled?: boolean;
    /** The section's main figure: large, above its row of buttons. */
    hero?: boolean;
  } = $props();

  const digits = $derived(Math.max(1, String(value ?? "–").length));

  function bump(dir: 1 | -1) {
    if (typeof value !== "number" || !Number.isFinite(value)) {
      if (dir === 1) {
        value = start ?? min;
        onchange();
      }
      return;
    }
    const next = Math.round((value + dir * step) * 100) / 100;
    if (next < min || next > max) return;
    value = next;
    onchange();
  }
</script>

<div class="row" class:off={disabled} class:hero>
  <div class="text">
    <span class="title">{title}{#if info}<InfoTip label="About {title}">{@render info()}</InfoTip>{/if}</span>
    {#if desc}<small class="muted">{desc}</small>{/if}
  </div>
  <div class="ctl">
    <button type="button" class="pm" aria-label="{title} down" {disabled} onclick={() => bump(-1)}>−</button>
    <label class="num">
      <input
        type="number" inputmode="decimal" {min} {max} {step} placeholder="–" aria-label={title} {disabled}
        style:width="{digits + 0.6}ch" data-thr={dataKey} bind:value {onkeydown}
        onchange={onchange} onfocus={(e) => e.currentTarget.select()}
      />
      <span class="unit">{unit}</span>
    </label>
    <button type="button" class="pm" aria-label="{title} up" {disabled} onclick={() => bump(1)}>+</button>
  </div>
</div>

<style>
  .row { display: flex; align-items: center; justify-content: space-between; gap: 1rem; padding: 0.45rem 0; min-height: 4.4rem; }
  .row.off { opacity: 0.5; }
  .text { display: flex; flex-direction: column; gap: 0.15rem; min-width: 0; }
  .title { font-size: 1.05rem; font-weight: 600; display: inline-flex; align-items: center; gap: 0.15rem; }
  small { font-size: 0.82rem; line-height: 1.35; }
  .ctl { display: flex; align-items: center; gap: 0.4rem; flex: none; }
  .pm { width: 3rem; height: 3rem; padding: 0; font-size: 1.4rem; line-height: 1; }
  .num { display: inline-flex; align-items: baseline; gap: 0.3rem; min-width: 5.2rem; justify-content: center; }
  input {
    background: transparent; border: none; border-bottom: 2px solid color-mix(in srgb, var(--muted) 45%, transparent); border-radius: 0;
    padding: 0 0 0.05rem; text-align: center; font-size: 1.9rem; font-weight: 700; line-height: 1.15; min-width: 1.6ch;
    font-variant-numeric: tabular-nums; appearance: textfield; -moz-appearance: textfield;
  }
  input::-webkit-outer-spin-button, input::-webkit-inner-spin-button { -webkit-appearance: none; margin: 0; }
  input::placeholder { color: var(--muted); font-weight: 400; }
  input:focus { border-bottom-color: var(--primary); }
  .unit { color: var(--muted); font-size: 0.95rem; min-width: 1.6rem; }
  .hero { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 0 8px; }
  .hero .ctl { display: contents; }
  .hero .title { color: var(--muted); }
  .hero .num { grid-column: 1; grid-row: 2; justify-content: flex-start; gap: 12px; }
  .hero input { font-size: 4.5rem; font-weight: 800; line-height: 1; letter-spacing: -0.03em; text-align: left; }
  .hero .unit { font-size: 1.06rem; font-weight: 600; }
  .hero .pm { grid-row: 1 / 3; align-self: center; width: 4rem; height: 4rem; border-radius: 50%; }
  @media (max-width: 560px) {
    .row { flex-wrap: wrap; }
    /* A phone: the unit goes under the number, which is never cropped. */
    .hero .num { flex-direction: column; align-items: flex-start; gap: 6px; }
    .hero input { flex: none; font-size: clamp(3rem, 16vw, 4.5rem); }
  }
</style>
