<script lang="ts" generics="T extends string | number">
  // A small choice of options; tap one to pick it.
  let {
    options,
    value,
    onchange,
    label,
  }: { options: { value: T; label: string }[]; value: T; onchange: (v: T) => void; label: string } = $props();
</script>

<div class="seg" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <button role="radio" aria-checked={o.value === value} class:on={o.value === value} onclick={() => onchange(o.value)}>
      {o.label}
    </button>
  {/each}
</div>

<style>
  /* Connected pills: the picked one is round and filled. */
  .seg { display: inline-flex; gap: 3px; }
  button { background: var(--high); color: var(--muted); min-height: 48px; padding: 0.4rem 1.1rem; border-radius: 8px; }
  button:first-child { border-radius: 24px 8px 8px 24px; }
  button:last-child { border-radius: 8px 24px 24px 8px; }
  button.on { background: var(--primary); color: var(--on-primary); font-weight: 600; border-radius: 24px; }
</style>
