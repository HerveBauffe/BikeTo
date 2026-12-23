<script lang="ts">
  // A tonal row: an icon, a title with a line under it, and an optional action at the end.
  // With `onclick`, the icon and text are one button. Rows in a `.rows` group share their corners.
  import type { Snippet } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";

  let { icon, title, sub, warn = false, onclick, end }: {
    icon: IconName; title: string; sub?: string | null; warn?: boolean; onclick?: () => void; end?: Snippet;
  } = $props();
</script>

{#snippet body()}
  <span class="icon" class:warn><Icon name={icon} /></span>
  <span class="text"><b>{title}</b>{#if sub}<span>{sub}</span>{/if}</span>
{/snippet}

<div class="inforow">
  {#if onclick}
    <button class="main" {onclick}>{@render body()}{#if !end}<Icon name="chevron" size={20} />{/if}</button>
  {:else}
    <div class="main">{@render body()}</div>
  {/if}
  {@render end?.()}
</div>

<style>
  .inforow { display: flex; align-items: center; min-width: 0; background: var(--low); border-radius: var(--row-radius, 24px); }
  .inforow > :global(button:last-child:not(.main)) { flex: none; margin-right: 18px; }
  .main { flex: 1; min-width: 0; display: flex; align-items: center; gap: 16px; padding: 14px 18px; min-height: 72px; text-align: left; color: var(--text); }
  button.main { background: transparent; border: 0; border-radius: inherit; font-weight: 400; }
  .main > :global(svg) { color: var(--muted); flex: none; }
  .icon { display: grid; place-items: center; flex: none; width: 44px; height: 44px; border-radius: 14px; background: var(--secondary-container); color: var(--on-secondary-container); }
  .icon.warn { background: var(--high); color: var(--warn); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .text b { font-weight: 600; }
  .text span { color: var(--muted); font-size: 0.88rem; }
</style>
