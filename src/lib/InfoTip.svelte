<script lang="ts">
  // The (i) button: opens a small popover with its children. Escape or a tap outside closes it.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { closeOnEscape } from "./escape";

  let { label, children, align = "left", wide = false }: {
    label: string;
    children: Snippet;
    align?: "left" | "right";
    wide?: boolean;
  } = $props();

  let open = $state(false);
  let root: HTMLSpanElement | undefined = $state();

  $effect(() => {
    if (!open) return;
    const off = closeOnEscape(() => (open = false));
    const away = (e: PointerEvent) => {
      if (root && !root.contains(e.target as Node)) open = false;
    };
    window.addEventListener("pointerdown", away);
    return () => {
      off();
      window.removeEventListener("pointerdown", away);
    };
  });
</script>

<span class="tip" bind:this={root}>
  <button type="button" class="i" aria-label={label} aria-expanded={open} onclick={() => (open = !open)}>
    <Icon name="info" size={18} />
  </button>
  {#if open}
    <div class="pop {align}" class:wide role="dialog" aria-label={label}>{@render children()}</div>
  {/if}
</span>

<style>
  .tip { position: relative; display: inline-flex; }
  .i { background: transparent; border: none; padding: 0.2rem; border-radius: 50%; color: var(--muted); display: inline-grid; place-items: center; line-height: 0; }
  .i:hover, .i[aria-expanded="true"] { color: var(--text); }
  .pop {
    position: absolute; z-index: 30; top: calc(100% + 0.35rem); width: min(18rem, 80vw); padding: 0.8rem 0.95rem;
    background: var(--high); border: 1px solid color-mix(in srgb, var(--muted) 35%, transparent); border-radius: 12px;
    box-shadow: 0 10px 30px rgb(0 0 0 / 0.35); font-size: 0.85rem; line-height: 1.45; color: var(--text); font-weight: 400;
    display: flex; flex-direction: column; gap: 0.6rem; text-align: left; letter-spacing: 0; text-transform: none;
  }
  .pop.left { left: -0.5rem; }
  .pop.right { right: -0.5rem; }
  .pop.wide { width: min(24rem, 86vw); }
  .pop :global(p) { margin: 0; }
</style>
