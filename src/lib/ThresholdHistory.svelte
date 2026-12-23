<script lang="ts">
  // Dated history of one threshold (D-50): value, from, source, with edit and delete.
  // A new value never rewrites the past: only the activities whose value on their day
  // changes are re-analysed, and the count is shown before each save/delete.
  import { dayOf } from "./analytics";
  import {
    METRICS, currentEntry, deleteThreshold, entriesOf, previewThreshold, reanalysisText, requestCounter, saveThreshold,
    shortDay, sourceLabel, validEntry, type Metric, type Threshold,
  } from "./thresholds";

  let { metric, all, onchanged }: {
    metric: Metric;
    all: Threshold[];
    /** After a save or delete: reload the list and the rider. */
    onchanged: (note: string) => void | Promise<void>;
  } = $props();

  const meta = $derived(METRICS[metric]);
  const rows = $derived(entriesOf(all, metric));
  /** The newest entries shown at first: an imported history can hold dozens. */
  const FEW = 5;
  let showAll = $state(false);
  const today = $derived(dayOf());
  const current = $derived(currentEntry(all, metric));
  const counter = requestCounter();
  let editing = $state<string | null>(null);
  let value = $state<number | null>(null);
  let from = $state("");
  let preview = $state("");
  let error = $state<string | null>(null);
  let confirmId = $state<string | null>(null);

  function edit(e: Threshold) {
    editing = e.id;
    value = e.value;
    from = e.from;
    preview = "";
    error = null;
    confirmId = null;
  }

  function stopEditing() {
    editing = null;
    counter.next();
  }

  async function refreshPreview() {
    const v = validEntry(metric, value, from);
    const n = counter.next();
    if (!editing || !v) {
      preview = "";
      return;
    }
    try {
      const text = reanalysisText(await previewThreshold(metric, v.value, v.from, editing));
      if (counter.isLatest(n)) preview = text;
    } catch (e) {
      if (counter.isLatest(n)) preview = "";
    }
  }

  async function save() {
    const v = validEntry(metric, value, from);
    if (!editing || !v) {
      error = `Enter ${meta.min}–${meta.max} ${meta.unit} and a date up to today.`;
      return;
    }
    const id = editing;
    try {
      const text = reanalysisText(await previewThreshold(metric, v.value, v.from, id));
      await saveThreshold({ id, metric, value: v.value, from: v.from });
      await onchanged(text ? `Saved, ${text.charAt(0).toLowerCase()}${text.slice(1)}` : "Saved");
      stopEditing();
    } catch (e) {
      error = String(e);
    }
  }

  async function remove(e: Threshold) {
    if (confirmId !== e.id) {
      confirmId = e.id;
      return;
    }
    try {
      await deleteThreshold(e.id);
      confirmId = null;
      await onchanged("Deleted");
    } catch (err) {
      error = String(err);
    }
  }
</script>

{#if rows.length > 0}
  <div class="hist" aria-label="{meta.label} history">
    <h3>{meta.label} history</h3>
    <ul>
      {#each showAll ? rows : rows.slice(0, FEW) as e (e.id)}
        <li class:current={current?.id === e.id}>
          {#if editing === e.id}
            <div class="edit">
              <input type="number" min={meta.min} max={meta.max} bind:value oninput={refreshPreview} aria-label="Value" />
              <span class="unit">{meta.unit}</span>
              <input type="date" max={today} bind:value={from} oninput={refreshPreview} onchange={refreshPreview} aria-label="From" />
              <button class="primary" onclick={save}>Save</button>
              <button onclick={() => stopEditing()}>Cancel</button>
            </div>
            {#if preview}<p class="note muted">{preview}</p>{/if}
            {#if error}<p class="note bad">{error}</p>{/if}
          {:else}
            <span class="val"><b>{e.value}</b> {meta.unit}</span>
            <span class="from muted">from {shortDay(e.from)}</span>
            <span class="src muted">{sourceLabel(e.source)}</span>
            {#if current?.id === e.id}<span class="tag">current</span>{/if}
            <span class="acts">
              <button onclick={() => edit(e)} aria-label="Edit {meta.label} from {shortDay(e.from)}">Edit</button>
              <button class="danger" onclick={() => remove(e)} onblur={() => (confirmId = null)} aria-label="Delete {meta.label} from {shortDay(e.from)}">
                {confirmId === e.id ? "Confirm" : "Delete"}
              </button>
            </span>
          {/if}
        </li>
      {/each}
    </ul>
    {#if rows.length > FEW}
      <button class="more" aria-expanded={showAll} onclick={() => (showAll = !showAll)}>{showAll ? "Show fewer" : `Show all ${rows.length}`}</button>
    {/if}
  </div>
{/if}

<style>
  .hist { margin: 0.2rem 0 0.8rem; }
  .more { margin-top: 0.3rem; background: transparent; font-weight: 600; }
  h3 { margin: 0 0 0.3rem; font-size: 0.85rem; font-weight: 600; color: var(--muted); }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.25rem; }
  li { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem 0.8rem; padding: 0.3rem 0.5rem; border-radius: 0.5rem; }
  li.current { background: color-mix(in srgb, var(--primary) 10%, transparent); }
  .val { min-width: 5.5rem; font-variant-numeric: tabular-nums; }
  .from, .src { font-size: 0.85rem; }
  .tag { font-size: 0.86rem; color: var(--primary); font-weight: 600; }
  .acts { margin-left: auto; display: flex; gap: 0.4rem; }
  .acts button, .edit button { padding: 0.3rem 0.7rem; font-size: 0.85rem; }
  .edit { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem; width: 100%; }
  .edit input[type="number"] { width: 5.5rem; text-align: right; }
  .unit { color: var(--muted); font-size: 0.85rem; }
  .note { flex-basis: 100%; margin: 0; font-size: 0.8rem; }
  .bad { color: var(--bad); }
</style>
