<script lang="ts">
  // A ⋮ button and its menu. Escape, or a tap outside, closes it.
  import Icon from "./Icon.svelte";
  import { closeOnEscape } from "./escape";

  interface Item { label: string; onclick: () => void; disabled?: boolean; danger?: boolean }
  let { label, items }: { label: string; items: Item[] } = $props();

  let open = $state(false);
  let button: HTMLButtonElement;

  function close() {
    open = false;
    button?.focus();
  }
  $effect(() => {
    if (open) return closeOnEscape(close);
  });
  const focusFirst = (el: HTMLElement) => el.querySelector<HTMLElement>("button:not(:disabled)")?.focus();

  function pick(i: Item) {
    close();
    i.onclick();
  }
</script>

<div class="wrap">
  <button class="more" bind:this={button} aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open}
    onclick={() => (open ? close() : (open = true))}><Icon name="more" size={24} /></button>
  {#if open}
    <div class="backdrop" role="presentation" onclick={close}></div>
    <div class="menu" role="menu" use:focusFirst>
      {#each items as i (i.label)}
        <button role="menuitem" class:danger={i.danger} disabled={i.disabled} onclick={() => pick(i)}>{i.label}</button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .wrap { position: relative; flex: none; }
  .more { display: grid; place-items: center; width: 48px; height: 48px; padding: 0; background: transparent; color: inherit; }
  .backdrop { position: fixed; inset: 0; z-index: 8; }
  .menu {
    position: absolute; z-index: 9; top: calc(100% + 4px); right: 0; min-width: 12rem; padding: 8px;
    display: flex; flex-direction: column; border-radius: 20px; background: var(--highest); box-shadow: 0 8px 28px rgb(0 0 0 / 0.35);
  }
  .menu button { min-height: 48px; padding: 0 1rem; border-radius: 14px; background: transparent; color: var(--text); text-align: left; white-space: nowrap; }
  .menu .danger { color: var(--bad); }
  .menu button:focus-visible { outline-offset: -3px; }
</style>
