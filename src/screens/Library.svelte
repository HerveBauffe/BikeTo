<script lang="ts">
  // The workout library (D-31): search, Free ride and a menu (Import, Select) on top, one chip row
  // with counts and Type | Length, then one section per group with a horizontal row of cards. A chip
  // (or "Show all") shows that group as a wrapping grid. Create floats at the bottom.
  // Select mode (from the menu): a tap toggles a card instead of opening it, and a
  // bar docked at the bottom offers Select all shown, Clear, Delete N (confirm dialog) and Done.
  // Escape leaves the mode (or closes the confirm dialog).
  import { onMount } from "svelte";
  import { closeOnEscape } from "../lib/escape";
  import { session, startFreeRide } from "../lib/stores/session.svelte";
  import { library, refreshLibrary, openWorkout, openEditor, importFiles, deleteWorkouts } from "../lib/stores/library.svelte";
  import {
    activeChip, allSelected, chips, sections, selectAll, selectedIn, shownIds, toggleId, type Chip, type GroupBy,
  } from "../lib/libraryView";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import CardRow from "../lib/CardRow.svelte";
  import WorkoutCard from "../lib/WorkoutCard.svelte";

  let fileInput: HTMLInputElement;
  let busy = $state(false);
  let note = $state<string | null>(null);
  /** Rows wider than the screen (they get "Show all"). */
  let overflowing = $state<Record<string, boolean>>({});
  /** Select mode and the selected ids (kept across chip and search changes). */
  let selecting = $state(false);
  let selected = $state<Set<string>>(new Set());
  let confirming = $state(false);
  let deleting = $state(false);

  const f = library.filter;
  const chipRow = $derived(chips(library.list, f));
  const chip = $derived(activeChip(library.list, f));
  const shown = $derived(sections(library.list, f));
  const asRows = $derived(chip === "all");
  const visibleIds = $derived(shownIds(shown));
  const picked = $derived(selectedIn(selected, library.list));
  const pickedBuiltIns = $derived(picked.filter((w) => w.source === "builtIn").length);
  const plural = (n: number) => `${n} workout${n === 1 ? "" : "s"}`;

  onMount(() => {
    void refreshLibrary();
  });

  // Escape leaves select mode (an open confirm dialog closes first).
  $effect(() => {
    if (selecting) return closeOnEscape(stopSelecting);
  });

  // ---- Select mode ----

  function startSelecting() {
    selecting = true;
    note = null;
  }

  function stopSelecting() {
    selecting = false;
    selected = new Set();
  }

  function onCard(id: string) {
    if (!selecting) void openWorkout(id);
    else selected = toggleId(selected, id);
  }

  function openConfirm() {
    if (picked.length) confirming = true;
  }

  const closeConfirm = () => (confirming = false);

  async function doDeleteSelected() {
    const ids = picked.map((w) => w.id);
    confirming = false;
    deleting = true;
    try {
      const n = await deleteWorkouts(ids);
      selecting = false;
      selected = new Set();
      note = `Deleted ${plural(n)}.`;
    } catch (e) {
      note = `Delete failed: ${e}`;
    }
    deleting = false;
  }

  function pickChip(c: Chip) {
    f.chip = c;
  }

  function setGroupBy(by: GroupBy) {
    f.groupBy = by;
    if (f.chip !== "favorites") f.chip = "all";
  }

  async function freeRide() {
    if (busy) return;
    busy = true;
    await startFreeRide();
    busy = false;
  }

  async function onFiles(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const files = input.files ? [...input.files] : [];
    input.value = "";
    if (!files.length) return;
    note = null;
    try {
      const r = await importFiles(files);
      const parts: string[] = [];
      if (r.imported.length) parts.push(`Imported ${r.imported.length} workout${r.imported.length > 1 ? "s" : ""}.`);
      for (const s of r.skipped) parts.push(`${s.fileName}: ${s.reason}.`);
      note = parts.join(" ");
      if (r.imported.length) {
        // show what was imported
        f.chip = "all";
        f.query = "";
      }
    } catch (err) {
      note = `Import failed: ${err}`;
    }
  }
</script>

<div class="head">
  <h1>Library</h1>
  <label class="search">
    <Icon name="search" />
    <input type="search" placeholder="Search workouts" aria-label="Search workouts" bind:value={f.query}
      onkeydown={(e) => { if (e.key === "Escape") { f.query = ""; e.currentTarget.blur(); } }} />
  </label>
  <button class="free" disabled={busy} onclick={freeRide} title="No targets. Virtual gears on the shift buttons."><Icon name="play" />Free ride</button>
  <MenuButton label="More: import, select" items={[
    { label: "Import .zwo files", onclick: () => fileInput.click() },
    selecting ? { label: "Stop selecting", onclick: stopSelecting }
      : { label: "Select workouts", onclick: startSelecting, disabled: !library.list.length },
  ]} />
</div>

{#if session.error}<p class="error">{session.error}</p>{/if}
{#if library.error}<p class="error">{library.error}</p>{/if}
{#if note}<p class="muted" role="status">{note}</p>{/if}

<div class="filters">
  <div class="chips" role="group" aria-label={f.groupBy === "type" ? "Workout type" : "Workout length"}>
    {#each chipRow as c (c.id)}
      <button class="chip" class:on={chip === c.id} aria-pressed={chip === c.id} onclick={() => pickChip(c.id)}>
        {c.label}{#if library.loaded}<span class="count">{c.count}</span>{/if}
      </button>
    {/each}
  </div>
  <Segmented label="Group by" value={f.groupBy} onchange={setGroupBy}
    options={[{ value: "type", label: "Type" }, { value: "length", label: "Length" }]} />
</div>

{#if library.loaded && shown.length === 0}
  <p class="muted empty">
    {library.list.length ? "No workout matches." : "No workouts yet. Create one or import .zwo files."}
  </p>
{/if}

<div class:selecting>
{#each shown as s (s.id)}
  <section class="group">
    <div class="ghead">
      <h2>{s.label}</h2>
      <span class="gcount">{s.items.length}</span>
      {#if asRows && overflowing[s.id]}
        <button class="showall" onclick={() => pickChip(s.id)}>Show all</button>
      {/if}
    </div>
    {#if asRows}
      <CardRow items={s.items} onopen={onCard} {selecting} {selected}
        onoverflow={(o) => { if (overflowing[s.id] !== o) overflowing[s.id] = o; }} />
    {:else}
      <div class="grid">
        {#each s.items as w (w.id)}
          <WorkoutCard {w} onopen={() => onCard(w.id)} {selecting} selected={selected.has(w.id)} />
        {/each}
      </div>
    {/if}
  </section>
{/each}
</div>

<div class="barspace" aria-hidden="true"></div>
{#if !selecting}
  <button class="primary create" onclick={() => openEditor(null)}><Icon name="plus" size={26} />Create</button>
{:else}
  <div class="selbar" role="toolbar" aria-label="Selection">
    <span class="selcount" aria-live="polite"><b>{picked.length}</b> selected</span>
    <button disabled={allSelected(selected, visibleIds)} onclick={() => (selected = selectAll(selected, visibleIds))}>
      Select all shown{#if visibleIds.length}<span class="count">{visibleIds.length}</span>{/if}
    </button>
    <button disabled={!picked.length} onclick={() => (selected = new Set())}>Clear</button>
    <button class="danger" disabled={!picked.length || deleting} onclick={openConfirm}>
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M9.5 7V4.5h5V7M6.5 7l1 12.5h9l1-12.5M10 11v5.5M14 11v5.5" /></svg>Delete {picked.length || ""}
    </button>
    <button onclick={stopSelecting}>Done</button>
  </div>
{/if}

{#if confirming}
  <Dialog title={`Delete ${plural(picked.length)}?`} keep={`Keep ${picked.length === 1 ? "it" : "them"}`} confirm="Delete" danger onclose={closeConfirm} onconfirm={doDeleteSelected}>
    <p>
      {picked.length === 1 ? "It leaves" : "They leave"} the library. Rides of {picked.length === 1 ? "it" : "them"} stay in History.
      {#if pickedBuiltIns}
        {pickedBuiltIns === 1 ? "One is a built-in workout: it" : `${pickedBuiltIns} are built-in workouts: they`} can't be restored automatically.
      {/if}
    </p>
  </Dialog>
{/if}

<input bind:this={fileInput} type="file" multiple accept=".zwo,.xml,application/xml,text/xml" hidden onchange={onFiles} />

<style>
  .head { display: flex; align-items: center; gap: 16px; }
  h1 { margin: 0 16px 0 0; }
  .search { flex: 1; min-width: 0; display: flex; align-items: center; gap: 14px; height: 56px; padding: 0 22px; border-radius: 28px; background: var(--high); color: var(--muted); }
  .search:focus-within { outline: 3px solid var(--primary); outline-offset: 2px; }
  .search input { flex: 1; min-width: 0; padding: 0; border: 0; background: transparent; outline: 0; }
  .free { display: flex; align-items: center; gap: 10px; flex: none; min-height: 56px; border-radius: 28px; background: var(--secondary-container); color: var(--on-secondary-container); font-weight: 600; }

  .filters { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; margin: 20px 0 22px; }
  .filters > :global(.seg) { flex: none; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip { min-height: 48px; padding: 0 0.8rem; background: transparent; border-color: var(--line); font-size: 0.9rem; }
  .chip.on { background: var(--primary); color: var(--on-primary); border-color: transparent; font-weight: 600; }
  .count { margin-left: 0.45rem; font-size: 0.8rem; opacity: 0.8; font-variant-numeric: tabular-nums; }
  .empty { margin-top: 1.5rem; }

  .group { margin-top: 22px; }
  .ghead { display: flex; align-items: center; gap: 0.4rem; min-height: 24px; margin-bottom: 12px; color: var(--muted); }
  h2 { margin: 0; font-size: 1rem; }
  .gcount { font-weight: 600; font-variant-numeric: tabular-nums; }
  .showall { margin: -12px 0 -12px auto; min-height: 48px; background: none; color: var(--primary); font-size: 0.94rem; }
  .create {
    position: fixed; z-index: 5; right: 32px; bottom: calc(var(--nav-h) + 28px); height: 72px; padding: 0 30px 0 26px;
    display: flex; align-items: center; gap: 12px; font-size: 1.18rem; box-shadow: 0 6px 20px rgb(0 0 0 / 0.35);
  }

  /* Select mode: keep focused cards clear of the docked bar. */
  .selecting :global(.wcard) { scroll-margin-bottom: 6rem; }
  .barspace { height: 6.5rem; }
  .selbar {
    position: fixed; z-index: 5; left: calc(50% + var(--nav-w) / 2); bottom: calc(var(--nav-h) + 0.75rem); transform: translateX(-50%);
    width: min(calc(100% - var(--nav-w) - 1.5rem), 1160px); box-sizing: border-box;
    display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap;
    padding: 0.6rem 0.75rem; border-radius: 32px;
    background: var(--high); border: 1px solid color-mix(in srgb, var(--primary) 45%, transparent);
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.4);
  }
  .selbar button { display: inline-flex; align-items: center; gap: 0.45rem; padding: 0.7rem 1.1rem; font-size: 1rem; }
  .selbar svg { width: 1.1rem; height: 1.1rem; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
  .selcount { margin-right: auto; padding: 0 0.4rem; color: var(--muted); font-variant-numeric: tabular-nums; }
  .selcount b { color: var(--text); font-size: 1.1rem; }
  .danger { color: var(--bad); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 12px; }
  @media (max-width: 839px) {
    .head { flex-wrap: wrap; gap: 12px; }
    h1 { margin-right: auto; }
    .search { order: 1; flex-basis: 100%; }
    .filters { flex-direction: column; }
    .create { right: 20px; bottom: calc(var(--nav-h) + 16px); }
  }
</style>
