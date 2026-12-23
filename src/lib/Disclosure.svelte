<script lang="ts">
  // A collapsed row: a title and a one-line summary, the content opens below it.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let { title, summary = "", open = $bindable(false), id, children }: {
    title: string;
    summary?: string;
    open?: boolean;
    id?: string;
    children: Snippet;
  } = $props();
</script>

<div class="disc" class:open>
  <button type="button" class="head" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>
    <span class="text">
      <span class="title">{title}</span>
      {#if summary}<small class="muted">{summary}</small>{/if}
    </span>
    <span class="chev" aria-hidden="true"><Icon name="chevron" size={20} /></span>
  </button>
  {#if open}<div class="body" {id}>{@render children()}</div>{/if}
</div>

<style>
  .head {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem; width: 100%; text-align: left;
    background: transparent; padding: 0.7rem 0.5rem; border-radius: 16px; min-height: 3.2rem;
  }
  .text { display: flex; flex-direction: column; gap: 0.1rem; min-width: 0; }
  .title { font-weight: 600; }
  small { font-size: 0.8rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chev { color: var(--muted); display: inline-grid; transition: transform 0.15s; flex: none; }
  .open .chev { transform: rotate(90deg); }
  .body { padding: 0.2rem 0.5rem 0.5rem; }
  @media (prefers-reduced-motion: reduce) { .chev { transition: none; } }
</style>
