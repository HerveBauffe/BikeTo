<script lang="ts">
  // The rider's notes on a bike or a part: one line, which opens to the whole text.
  import Disclosure from "./Disclosure.svelte";

  let { text }: { text: string | null } = $props();

  const notes = $derived(text?.trim() ?? "");
  let open = $state(false);
</script>

{#if notes}
  <div class="notes">
    <Disclosure title="Notes" summary={open ? "" : notes} bind:open><p>{notes}</p></Disclosure>
  </div>
{/if}

<style>
  .notes { margin-top: 12px; padding: 4px 12px; border-radius: 20px; background: var(--low); }
  p { margin: 0; color: var(--muted); font-size: 0.92rem; white-space: pre-line; overflow-wrap: anywhere; }
</style>
