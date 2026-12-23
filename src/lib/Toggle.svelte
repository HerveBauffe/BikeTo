<script lang="ts">
  // A settings row that is one switch: A / Enter / tap flips it.
  let {
    label,
    hint = "",
    checked,
    onchange,
    disabled = false,
    leading = false,
  }: { label: string; hint?: string; checked: boolean; onchange: (v: boolean) => void; disabled?: boolean; /** The switch before its label. */ leading?: boolean } = $props();
</script>

<button class="toggle" class:leading role="switch" aria-checked={checked} {disabled} onclick={() => onchange(!checked)}>
  <span class="text">
    <span>{label}</span>
    {#if hint}<small class="muted">{hint}</small>{/if}
  </span>
  <span class="switch" class:on={checked} aria-hidden="true"><span class="knob"></span></span>
</button>

<style>
  .toggle {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    width: 100%; text-align: left; background: transparent; padding: 0.6rem 0.5rem; border-radius: 16px; min-height: 48px;
  }
  .leading { flex-direction: row-reverse; justify-content: flex-end; }
  .text { display: flex; flex-direction: column; gap: 0.1rem; }
  small { font-size: 0.8rem; }
  .switch {
    flex: none; width: 3.25rem; height: 2rem; border-radius: 999px; background: var(--highest);
    position: relative; transition: background 0.15s;
  }
  .knob {
    position: absolute; top: 0.5rem; left: 0.5rem; width: 1rem; height: 1rem; border-radius: 50%;
    background: var(--outline); transition: transform 0.15s, background 0.15s;
  }
  .switch.on { background: var(--primary); }
  .switch.on .knob { transform: translateX(1.25rem) scale(1.5); background: var(--on-primary); }
  @media (prefers-reduced-motion: reduce) { .switch, .knob { transition: none; } }
</style>
