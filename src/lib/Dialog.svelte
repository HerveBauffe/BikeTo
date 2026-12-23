<script lang="ts">
  // A short question in the middle of the screen. Escape, a tap outside or the first button leaves
  // things as they are.
  import { onMount, type Snippet } from "svelte";
  import { closeOnEscape } from "./escape";

  let { title, keep, confirm, danger = false, busy = false, onclose, onconfirm, children }: {
    title: string;
    /** The button that changes nothing. */
    keep: string;
    /** The button that acts; none for a choice made in `children`. */
    confirm?: string;
    danger?: boolean;
    busy?: boolean;
    onclose: () => void;
    onconfirm?: () => void;
    children?: Snippet;
  } = $props();
  let first: HTMLButtonElement;

  onMount(() => {
    const before = document.activeElement as HTMLElement | null;
    first.focus({ focusVisible: false } as FocusOptions);
    const off = closeOnEscape(() => onclose());
    return () => {
      off();
      before?.focus?.();
    };
  });
</script>

<div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog" role="alertdialog" aria-modal="true" aria-label={title}>
    <h2>{title}</h2>
    {#if children}<div class="body">{@render children()}</div>{/if}
    <div class="buttons">
      <button class="keep" bind:this={first} onclick={onclose}>{keep}</button>
      {#if confirm}<button class="act" class:danger disabled={busy} onclick={onconfirm}>{confirm}</button>{/if}
    </div>
  </div>
</div>

<style>
  .scrim { position: fixed; z-index: 12; inset: 0; display: grid; place-items: center; padding: 16px; background: rgb(0 0 0 / 0.55); }
  .dialog { box-sizing: border-box; width: min(30rem, 100%); max-height: 90dvh; overflow-y: auto; padding: 28px; border-radius: 32px; background: var(--high); }
  h2 { margin: 0; font-size: 1.4rem; }
  .body { margin-top: 12px; color: var(--muted); }
  .body :global(p) { margin: 0 0 8px; }
  .body :global(:is(input, select)) { background: var(--highest); }
  .buttons { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; margin-top: 24px; }
  .buttons button { min-height: 52px; padding: 0 24px; border-radius: 26px; font-weight: 600; }
  .keep { background: transparent; }
  .act { background: var(--primary); color: var(--on-primary); }
  .act.danger { background: var(--bad); color: var(--bg); }
</style>
