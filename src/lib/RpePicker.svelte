<script lang="ts">
  // RPE 1–10 (D-23), entered by touch, mouse or keyboard. The label follows the hovered or focused value.
  import { RPE_VALUES, rpeHint, rpeLabel } from "./rpe";

  let {
    value,
    onpick,
    compact = false,
  }: { value: number | null; /** Lower buttons, for a card among others. */ compact?: boolean; onpick: (rpe: number) => Promise<unknown> | void } = $props();

  let focused = $state<number | null>(null);
  let status = $state<"idle" | "saving" | "saved" | "error">("idle");
  let error = $state("");
  const shown = $derived(focused ?? value);

  async function pick(v: number) {
    status = "saving";
    try {
      await onpick(v);
      status = "saved";
    } catch (e) {
      error = String(e);
      status = "error";
    }
  }
</script>

<section class="rpe" class:compact aria-label="Perceived effort">
  <h2>How hard was it?</h2>
  <div class="scale" role="radiogroup" aria-label="Effort from 1 to 10">
    {#each RPE_VALUES as v (v)}
      <button
        class:selected={value === v}
        role="radio"
        aria-checked={value === v}
        aria-label="{v}: {rpeLabel(v)}"
        onfocus={() => (focused = v)}
        onblur={() => (focused = null)}
        onpointerenter={(e) => { if (e.pointerType === "mouse") focused = v; }}
        onpointerleave={() => (focused = null)}
        onclick={() => pick(v)}
      >{v}</button>
    {/each}
  </div>
  <p>
    <span><b>{shown != null ? `${shown}, ${rpeLabel(shown).toLowerCase()}` : rpeLabel(null)}</b>{#if shown != null}<span class="muted">{rpeHint(shown)}</span>{/if}</span>
    <span class="muted" role="status">{#if status === "saving"}Saving…{:else if status === "saved"}Saved{:else if status === "error"}<span class="err">{error}</span>{/if}</span>
  </p>
</section>

<style>
  h2 { margin: 0; font-size: 1.06rem; font-weight: 600; color: var(--muted); }
  .scale { display: grid; grid-template-columns: repeat(10, minmax(0, 1fr)); gap: 3px; margin-top: 12px; }
  button { height: 72px; min-width: 0; padding: 0; border-color: transparent; border-radius: 10px; font-size: 1.38rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  button:first-child { border-radius: 24px 10px 10px 24px; }
  button:last-child { border-radius: 10px 24px 24px 10px; }
  button.selected { border-radius: 36px; background: var(--primary); color: var(--on-primary); }
  .compact button { height: 48px; font-size: 1rem; }
  .compact p { font-size: 0.9rem; }
  p { display: flex; justify-content: space-between; gap: 12px; margin: 10px 0 0; }
  p b { font-weight: 600; margin-right: 10px; }
  .err { color: var(--bad); }
  @media (max-width: 600px) { button { height: 56px; font-size: 1.1rem; } }
</style>
