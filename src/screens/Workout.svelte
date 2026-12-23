<script lang="ts">
  // One library workout: profile chart, stats, time in zones, steps, description, and the actions
  // Ride, Favorite, Edit, Duplicate, Export .zwo, Delete (with confirmation).
  // Chart, stats, zones and steps show the indoor form (`workout_indoor_preview`, D-46): what
  // ▶ Ride plays. Edit and Export work on the stored workout.
  import { onMount } from "svelte";
  import { clock, dateTime, minutes } from "../lib/format";
  import { back, reset } from "../lib/stores/router.svelte";
  import { session } from "../lib/stores/session.svelte";
  import {
    library, loadCurrent, toggleFavorite, duplicateWorkout, deleteWorkout, exportWorkout, openEditor, rideWorkout,
  } from "../lib/stores/library.svelte";
  import { categoryLabel, zoneParts } from "../lib/libraryView";
  import { workoutParts } from "../lib/steps";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import Tiles, { type Tile } from "../lib/Tiles.svelte";
  import WorkoutProfile from "../lib/WorkoutProfile.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { indoorPreview, type IndoorPreview } from "../lib/editor";

  const d = $derived(library.current);
  const s = $derived(d?.summary ?? library.list.find((x) => x.id === library.currentId) ?? null);
  /** The indoor form of the loaded workout; null until computed (the stored summary shows). */
  let indoor = $state<IndoorPreview | null>(null);
  $effect(() => {
    const rec = d?.record;
    indoor = null;
    if (!rec) return;
    let live = true;
    indoorPreview(rec.workout, null, rec.id)
      .then((r) => { if (live) indoor = r; })
      .catch(() => {});
    return () => { live = false; };
  });
  /** What the screen shows: the indoor preview, else the stored summary. */
  const shown = $derived(indoor?.preview ?? s);
  const zones = $derived(shown ? zoneParts(shown.zoneS, shown.freeS) : []);
  const SOURCES = { builtIn: "built in", imported: "imported", created: "yours", generated: "generated" } as const;
  const about = $derived(s ? [categoryLabel(s.category), SOURCES[s.source], s.author, s.lastRiddenAt ? `last ridden ${dateTime(s.lastRiddenAt)}` : ""].filter(Boolean).join(", ") : "");
  const parts = $derived(shown ? workoutParts(shown.segments, settings.ftpW) : []);
  const tiles = $derived.by((): Tile[] => {
    if (!shown) return [];
    const top = Math.max(0, ...shown.segments.flatMap((x) => [x.powerStart ?? 0, x.powerEnd ?? 0]));
    return [
      { label: "Duration", value: minutes(shown.durationS) },
      { label: "TSS", value: String(Math.round(shown.tss)) },
      { label: "Intensity", value: shown.if.toFixed(2) },
      // threshold and above
      { label: "Hard riding", value: minutes(shown.zoneS.slice(3).reduce((t, z) => t + z, 0)) },
      ...(top ? [{ label: "Highest", value: String(Math.round(top * settings.ftpW)), unit: "W" }] : []),
    ];
  });

  let confirming = $state(false);
  let message = $state<string | null>(null);
  let busy = $state(false);

  function goBack() {
    if (!back()) reset("library");
  }

  onMount(() => {
    if (!library.current && library.currentId) loadCurrent();
  });

  async function run(f: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    message = null;
    try {
      await f();
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }

  const ride = () => run(async () => {
    if (!s) return;
    await rideWorkout(s.id);
    if (session.error) message = session.error;
  });
  const favorite = () => run(() => toggleFavorite(s!.id));
  const duplicate = () => run(async () => {
    await duplicateWorkout(s!.id);
    message = "Copy created. You are now looking at the copy.";
  });
  const doExport = () => run(async () => {
    const where = await exportWorkout(s!.id);
    message = where ? `Saved: ${where}` : null;
  });

  async function doDelete() {
    if (!s) return;
    const id = s.id;
    confirming = false;
    try {
      await deleteWorkout(id);
      goBack();
    } catch (e) {
      message = `Delete failed: ${e}`;
    }
  }
</script>

{#if s}
  <PageHead title={s.name} sub={about} back="Back to the library" onback={goBack}>
    {#snippet actions()}
      <button class="star" class:on={s.favorite} disabled={busy} onclick={favorite} aria-pressed={s.favorite} aria-label="Favorite" title="Favorite"><Icon name="star" /></button>
      <button onclick={() => openEditor(s.id)}>Edit</button>
      <MenuButton label="More for this workout" items={[
        { label: "Duplicate", onclick: duplicate, disabled: busy }, { label: "Export .zwo", onclick: doExport, disabled: busy },
        { label: "Delete", onclick: () => (confirming = true), danger: true },
      ]} />
    {/snippet}
  </PageHead>
  {#if message}<p class="msg muted">{message}</p>{/if}

  <div class="page">
    <div class="chart card"><WorkoutProfile segments={shown!.segments} durationS={shown!.durationS} ftpLine ticks ftpW={settings.ftpW} /></div>
    <Tiles label="Figures" items={tiles} />
    <div class="cols">
      <ol class="steps" aria-label="Steps">
        {#each parts as p, i (i)}
          <li><i style:background={p.color}></i><span class="name">{p.name}</span><span class="muted">{p.durationS % 60 ? clock(p.durationS) : minutes(p.durationS)}</span><b>{p.power}</b></li>
        {/each}
      </ol>
      <div class="side">
        {#if zones.length}
          <h2>Where the time goes</h2>
          <div class="bar" aria-hidden="true">{#each zones as z (z.label)}<span style:flex-grow={z.share} style:background={z.color}></span>{/each}</div>
          <ul class="legend">{#each zones as z (z.label)}<li><i style:background={z.color}></i>{z.label} <b>{minutes(z.s)}</b></li>{/each}</ul>
        {/if}
        {#if s.description}<p class="desc">{s.description}</p>{/if}
        {#if d?.cues.length}
          <details>
            <summary>{d.cues.length} text cue{d.cues.length > 1 ? "s" : ""}</summary>
            <ul>{#each d.cues as c, i (i)}<li><span class="muted">{clock(c.timeS)}</span> {c.message}</li>{/each}</ul>
          </details>
        {/if}
        <button class="primary ride" disabled={busy} onclick={ride}><Icon name="play" size={24} />Ride</button>
      </div>
    </div>
  </div>

  {#if confirming}
    <Dialog title="Delete this workout?" keep="Keep it" confirm="Delete" danger onclose={() => (confirming = false)} onconfirm={doDelete}>
      <p>{s.name} leaves the library. Rides of it stay in your history.</p>
    </Dialog>
  {/if}
{:else if library.error}
  <p class="error">{library.error}</p>
{:else}
  <p class="muted">Loading…</p>
{/if}

<style>
  .msg { margin: 0 0 12px; word-break: break-word; }
  .star { display: grid; place-items: center; width: 48px; padding: 0 !important; }
  .star:not(.on) :global(path) { fill: none; }
  .page { display: flex; flex-direction: column; gap: 12px; }
  .chart { height: 230px; box-sizing: border-box; }
  .cols { display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr); gap: 28px; }
  ol { display: flex; flex-direction: column; gap: 3px; margin: 0; padding: 0; list-style: none; border-radius: 24px; overflow: hidden; }
  .steps li { display: flex; align-items: center; gap: 14px; min-height: 54px; padding: 6px 20px; border-radius: 6px; background: var(--low); font-variant-numeric: tabular-nums; }
  .steps i { flex: none; width: 8px; height: 26px; border-radius: 4px; filter: var(--zone-filter); }
  .name { flex: 1; min-width: 0; font-weight: 600; }
  .steps b { min-width: 7.6rem; text-align: right; }
  .side { display: flex; flex-direction: column; gap: 12px; align-self: start; position: sticky; top: 1.75rem; }
  h2 { margin: 4px 0 0; font-size: 1.12rem; }
  .bar { display: flex; gap: 3px; height: 18px; filter: var(--zone-filter); }
  .bar span { flex-basis: 0; min-width: 4px; border-radius: 6px; }
  .legend { list-style: none; padding: 0; margin: 0; display: flex; flex-wrap: wrap; gap: 4px 18px; font-size: 0.94rem; }
  .legend li { display: inline-flex; align-items: center; gap: 7px; }
  .legend i { width: 10px; height: 10px; border-radius: 5px; filter: var(--zone-filter); }
  .desc { margin: 8px 0 0; line-height: 1.5; }
  summary { min-height: 44px; display: flex; align-items: center; cursor: pointer; color: var(--muted); }
  details ul { margin: 0; padding-left: 1.1rem; }
  .ride { display: flex; align-items: center; justify-content: center; gap: 12px; min-height: 64px; margin-top: 16px; border-radius: 32px; font-size: 1.18rem; }
  @media (max-width: 860px) { .cols { grid-template-columns: minmax(0, 1fr); } .side { position: static; grid-row: 1; } }
</style>
