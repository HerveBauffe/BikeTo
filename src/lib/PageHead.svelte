<script lang="ts">
  // The heading of a page opened from another one: back, title, a line under it, its actions.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let { title, sub = "", back = "Back", onback, actions }: {
    title: string; sub?: string; back?: string; onback: () => void; actions?: Snippet;
  } = $props();
</script>

<header>
  <button class="back" aria-label={back} title={back} onclick={onback}><Icon name="left" /></button>
  <div class="text"><h1>{title}</h1>{#if sub}<p>{sub}</p>{/if}</div>
  {#if actions}<div class="actions">{@render actions()}</div>{/if}
</header>

<style>
  header { display: flex; align-items: center; gap: 12px; min-height: 56px; margin-bottom: 16px; }
  .back { flex: none; display: grid; place-items: center; width: 48px; height: 48px; padding: 0; }
  .text { flex: 1 1 0; min-width: 0; }
  h1 { margin: 0; font-size: 2.1rem; line-height: 1.15; overflow-wrap: anywhere; }
  p { margin: 2px 0 0; color: var(--muted); font-size: 0.94rem; }
  .actions { display: flex; align-items: center; justify-content: flex-end; flex-wrap: wrap; gap: 10px; }
  .actions :global(> button) { min-height: 48px; padding-inline: 22px; font-weight: 600; }
  .actions :global(> button:not(.primary)) { background: var(--secondary-container); color: var(--on-secondary-container); }
  @media (max-width: 700px) { h1 { font-size: 1.55rem; } header { flex-wrap: wrap; } }
</style>
