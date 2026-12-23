<script lang="ts">
  // The scalloped badge: something done, or next. `ring` outlines it (today).
  import type { Snippet } from "svelte";
  import { cogPath } from "./cog";

  let { size = 44, fill = "var(--primary)", ring = null, children }: {
    size?: number; fill?: string; ring?: string | null; children?: Snippet;
  } = $props();

  const c = $derived(size / 2);
  const amp = $derived(size * 0.024);
  const outer = $derived(c - 1.5 - amp);
</script>

<span class="cog" style:width="{size}px" style:height="{size}px">
  <svg width={size} height={size} aria-hidden="true">
    {#if ring}<path d={cogPath(c, c, outer, amp)} fill="none" stroke={ring} stroke-width="2" />{/if}
    <path d={cogPath(c, c, ring ? outer - 5 : outer, amp)} {fill} />
  </svg>
  <span class="in">{@render children?.()}</span>
</span>

<style>
  .cog { position: relative; flex: none; display: grid; place-items: center; color: var(--on-primary); }
  svg { position: absolute; inset: 0; }
  .in { position: relative; display: flex; }
</style>
