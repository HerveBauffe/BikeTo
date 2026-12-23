<script lang="ts">
  // Workout editor: name and description, two modes over one
  // `Workout` (Blocks, Generate, D-49: no text mode), a live profile with duration / TSS
  // / IF in Blocks, and Save (create or update via workout_save). `library.editorId` = the
  // workout, null = a new one. Leaving with unsaved changes asks first (router leave guard).
  import { onMount } from "svelte";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import WorkoutProfile from "../lib/WorkoutProfile.svelte";
  import BlockEditor from "../lib/BlockEditor.svelte";
  import Generator from "../lib/Generator.svelte";
  import * as api from "../lib/library";
  import type { Category, Workout, WorkoutSource } from "../lib/library";
  import * as ed from "../lib/editor";
  import type { GenCard, Preview } from "../lib/editor";
  import {
    debounce, emptyWorkout, isDirty, latestOnly, snapshot, toRows, type Row,
  } from "../lib/editorModel";
  import { minutes } from "../lib/format";
  import { categoryLabel } from "../lib/libraryView";
  import { back, go, reset, router, setLeaveGuard } from "../lib/stores/router.svelte";
  import { library, saveWorkout } from "../lib/stores/library.svelte";
  import { settings } from "../lib/stores/settings.svelte";

  type Mode = "blocks" | "generate";
  const MODES: { value: Mode; label: string }[] = [
    { value: "blocks", label: "Blocks" },
    { value: "generate", label: "Generate" },
  ];

  const editingId = library.editorId;

  // ---- the workout being edited ----
  let base = $state<Workout>(emptyWorkout());
  let name = $state("");
  let description = $state("");
  let rows = $state<Row[]>([]);
  let categoryOverride = $state<Category | null>(null);
  let source = $state<WorkoutSource>("created");
  let initial = $state(snapshot(emptyWorkout()));
  let loaded = $state(editingId == null);
  let loadError = $state<string | null>(null);

  const workout = $derived<Workout>({ ...base, name, description, blocks: rows.map((r) => r.block) });

  let mode = $state<Mode>("blocks");
  let preview = $state<Preview | null>(null);
  let notice = $state<string | null>(null);
  let saving = $state(false);

  const dirty = $derived(loaded && isDirty(initial, workout));
  const ftpW = $derived(settings.ftpW);

  function load(w: Workout) {
    const { blocks, name: n, description: d, ...rest } = w;
    base = { ...rest, name: "", description: "", blocks: [] };
    name = n;
    description = d;
    rows = toRows(blocks);
  }

  onMount(() => {
    if (editingId) {
      api.get(editingId).then(
        (d) => {
          load(d.record.workout);
          categoryOverride = d.record.categoryOverride;
          source = d.record.source;
          initial = snapshot(workout);
          loaded = true;
        },
        (e) => (loadError = String(e)),
      );
    }
    const removeGuard = setLeaveGuard((proceed) => {
      if (!dirty) return false;
      askLeave(proceed);
      return true;
    });
    return () => {
      removeGuard();
      previewSoon.cancel();
    };
  });

  // ---- live preview ----
  const previewSeq = latestOnly();
  const previewSoon = debounce(async (w: Workout) => {
    try {
      const p = await previewSeq(ed.preview(w));
      if (p) preview = p.value;
    } catch (e) {
      notice = String(e);
    }
  }, 200);

  $effect(() => {
    const w = $state.snapshot(workout) as Workout;
    previewSoon(w);
  });

  function setMode(m: Mode) {
    if (m === mode) return;
    notice = null;
    mode = m;
  }

  // ---- generator ----
  function useOption(c: GenCard) {
    load(c.workout);
    preview = c.preview;
    if (!editingId) source = "generated";
    notice = `“${c.workout.name}” loaded. Change it here, then save.`;
    mode = "blocks";
  }

  async function saveOption(c: GenCard) {
    load(c.workout);
    if (!editingId) source = "generated";
    await save();
  }

  // ---- save / leave ----
  async function save() {
    if (saving) return;
    notice = null;
    if (!name.trim()) {
      notice = "Give the workout a name.";
      nameEl?.focus();
      return;
    }
    saving = true;
    try {
      const w = $state.snapshot(workout) as Workout;
      await saveWorkout({ id: editingId, workout: w, categoryOverride, source: editingId ? undefined : source });
      initial = snapshot(w);
      leave(true);
    } catch (e) {
      notice = String(e);
    }
    saving = false;
  }

  /** Leave the editor (the guard sees no changes once saved; Cancel asks first). */
  function leave(saved = false) {
    if (saved) {
      // Show the saved workout; the editor doesn't stay in the history.
      if (router.stack.at(-1) === "workout") back();
      else go("workout", true);
    } else if (!back()) reset("library");
  }

  function cancel() {
    if (dirty) askLeave(() => {
      initial = snapshot(workout);
      leave();
    });
    else leave();
  }

  // ---- "discard changes?" dialog ----
  let leaving = $state<(() => void) | null>(null);
  let nameEl: HTMLInputElement | undefined = $state();

  function askLeave(proceed: () => void) {
    leaving = proceed;
  }

  function stay() {
    leaving = null;
  }


  function discard() {
    const p = leaving;
    leaving = null;
    initial = snapshot(workout);
    p?.();
  }
</script>

<header>
  <button class="back" aria-label="Back without saving" title="Back" onclick={cancel}><Icon name="left" /></button>
  <h1 class="sr">{editingId ? "Edit workout" : "New workout"}</h1>
  <input class="title" bind:this={nameEl} bind:value={name} aria-label="Name" placeholder="Name your workout" maxlength="120" disabled={!loaded} />
  <Segmented label="Editing mode" options={MODES} value={mode} onchange={setMode} />
  <button class="primary save" disabled={saving || !loaded} onclick={save}>{saving ? "Saving…" : "Save"}</button>
</header>

{#if loadError}
  <p class="error">{loadError}</p>
{:else if !loaded}
  <p class="muted">Loading…</p>
{:else}
  {#if notice}<p class="notice" role="status">{notice}</p>{/if}
  {#if mode === "blocks"}
    <div class="preview card">
      <div class="chart">
        {#if preview && preview.segments.length}
          <WorkoutProfile segments={preview.segments} durationS={preview.durationS} ftpLine ticks />
        {:else}
          <p class="muted empty">The profile shows here.</p>
        {/if}
      </div>
      <dl>
        <div><dt>Time</dt><dd>{preview ? minutes(preview.durationS) : "—"}</dd></div>
        <div><dt>TSS</dt><dd>{preview ? Math.round(preview.tss) : "—"}</dd></div>
        <div><dt>Intensity</dt><dd>{preview ? preview.if.toFixed(2) : "—"}</dd></div>
        {#if preview && rows.length}<div><dt>Type</dt><dd>{categoryLabel(categoryOverride ?? preview.category)}</dd></div>{/if}
      </dl>
    </div>
    {#if preview?.problem && rows.length}<p class="problem">{preview.problem}</p>{/if}
    <BlockEditor {rows} {ftpW} onchange={(r) => (rows = r)} />
    <label class="descr">
      <span>Description</span>
      <textarea bind:value={description} rows="2" placeholder="What it trains, how to ride it"></textarea>
    </label>
  {:else}
    <Generator onuse={useOption} onsave={saveOption} {saving} />
  {/if}
{/if}

{#if leaving}
  <Dialog title="Discard your changes?" keep="Keep editing" confirm="Discard" danger onclose={stay} onconfirm={discard}>
    <p>This workout has changes you haven't saved.</p>
  </Dialog>
{/if}

<style>
  header { display: flex; align-items: center; flex-wrap: wrap; gap: 12px; min-height: 56px; margin-bottom: 16px; }
  .back { flex: none; display: grid; place-items: center; width: 48px; height: 48px; padding: 0; }
  .title { flex: 1 1 14rem; min-width: 0; padding: 4px 0; border: 0; border-bottom: 2px solid var(--outline); border-radius: 0; background: transparent; font-size: 1.9rem; font-weight: 700; letter-spacing: -0.01em; }
  .title:focus { border-color: var(--primary); }
  .title:focus-visible { outline: none; }
  .title::placeholder { color: var(--muted); font-weight: 600; }
  .save { min-height: 48px; min-width: 6.5rem; padding: 0 28px; }
  .preview { display: grid; grid-template-columns: minmax(0, 1fr) 11rem; gap: 32px; align-items: center; margin-bottom: 14px; }
  .chart { height: 130px; }
  .empty { margin: 0; height: 100%; display: grid; place-items: center; }
  dl { display: flex; flex-direction: column; gap: 6px; margin: 0; }
  dl div { display: flex; align-items: baseline; justify-content: space-between; gap: 12px; }
  dt { color: var(--muted); }
  dd { margin: 0; font-size: 1.12rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  .problem { margin: 0 0 12px; color: var(--warn); }
  .notice { margin: 0 0 12px; color: var(--muted); }
  .descr { display: flex; flex-direction: column; gap: 6px; margin-top: 18px; color: var(--muted); font-size: 0.94rem; }
  textarea { font: inherit; font-size: 1rem; color: var(--text); background: var(--low); border: 2px solid transparent; border-radius: 20px; padding: 14px 18px; resize: vertical; }
  textarea:focus { border-color: var(--primary); outline: none; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  @media (max-width: 760px) {
    .preview { grid-template-columns: minmax(0, 1fr); gap: 14px; }
    dl { flex-flow: row wrap; gap: 4px 24px; }
    .title { flex-basis: calc(100% - 60px); font-size: 1.5rem; }
  }
</style>
