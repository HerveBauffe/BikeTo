<script lang="ts">
  // A bottom sheet over the current screen. A tap on the handle or pulling it down, a tap outside or
  // Escape closes it. The handle stays in reach when the sheet is scrolled.
  import { onMount, type Snippet } from "svelte";
  import { closeOnEscape } from "./escape";
  import { pullCloses } from "./pull";

  let { label, onclose, children }: { label: string; onclose: () => void; children: Snippet } = $props();
  let el: HTMLElement;

  /** How far down the sheet is pulled (px). */
  let pulled = $state(0);
  let pull: { y: number; t: number; moved: boolean } | null = $state(null);
  /** The click that ends a pull is not a tap. */
  let wasPull = false;

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    pull = { y: e.clientY, t: performance.now(), moved: false };
    wasPull = false;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (!pull) return;
    const dy = e.clientY - pull.y;
    if (Math.abs(dy) > 6) pull.moved = wasPull = true;
    if (pull.moved) pulled = Math.max(0, dy);
  }
  function up(e: PointerEvent) {
    const p = pull;
    pull = null;
    pulled = 0;
    if (p?.moved && pullCloses(e.clientY - p.y, performance.now() - p.t)) onclose();
  }
  function cancel() {
    pull = null;
    pulled = 0;
  }

  onMount(() => {
    const before = document.activeElement as HTMLElement | null;
    el.focus();
    const off = closeOnEscape(() => onclose());
    return () => {
      off();
      before?.focus?.();
    };
  });
</script>

<div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="sheet" role="dialog" aria-modal="true" aria-label={label} tabindex="-1" bind:this={el}
    class:pulling={pull?.moved} style:translate={pulled ? `0 ${pulled}px` : null}>
    <button class="handle" aria-label="Close" onclick={() => !wasPull && onclose()}
      onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={cancel}></button>
    {@render children()}
  </div>
</div>

<style>
  .scrim { position: fixed; z-index: 10; inset: 0; display: flex; align-items: flex-end; justify-content: center; background: rgb(0 0 0 / 0.55); }
  .sheet {
    box-sizing: border-box; width: min(1056px, 100%); max-height: calc(100dvh - var(--safe-t) - 24px); overflow-y: auto; overscroll-behavior: contain;
    padding: 0 40px 32px; border-radius: 36px 36px 0 0; background: var(--low); outline: none; animation: rise 0.22s ease-out; transition: translate 0.18s ease-out;
  }
  .sheet.pulling { transition: none; }
  .handle { position: sticky; z-index: 1; top: 0; display: block; width: 100%; height: 44px; padding: 0; border-radius: 0; background: var(--low); touch-action: none; }
  .handle::before { content: ""; display: block; width: 44px; height: 5px; margin: auto; border-radius: 3px; background: var(--outline); }
  @keyframes rise { from { transform: translateY(40px); opacity: 0; } }
  @media (prefers-reduced-motion: reduce) { .sheet { animation: none; transition: none; } }
  @media (max-width: 700px) { .sheet { padding: 0 16px calc(20px + var(--safe-b)); } }
</style>
