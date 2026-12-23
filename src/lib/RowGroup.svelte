<script lang="ts">
  // One icon tile with its rows: a single value, or several related ones under the same icon.
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let { icon, children, id }: { icon: "heart" | "trainer" | "controller"; children: Snippet; id?: string } = $props();
</script>

<div class="group" {id}>
  <span class="tile" aria-hidden="true"><Icon name={icon} /></span>
  <div class="rows">{@render children()}</div>
</div>

<style>
  .group { display: grid; grid-template-columns: 3rem minmax(0, 1fr); gap: 0 0.9rem; padding: 0.7rem 0; border-top: 1px solid var(--high); }
  .group:first-child { border-top: none; }
  .tile {
    width: 3rem; height: 3rem; border-radius: 14px; background: var(--secondary-container); color: var(--on-secondary-container);
    display: inline-grid; place-items: center; margin-top: 0.15rem;
  }
  .rows { min-width: 0; display: flex; flex-direction: column; }
</style>
