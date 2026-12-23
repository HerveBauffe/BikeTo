<script lang="ts">
  // One bike (D-38): its form (name, kind, notes, usage before tracking, default-for ride types
  // each from a date), usage, the component tree, its own tasks, recent rides, Retire / Delete.
  // Saving changed defaults asks whether past rides should be assigned (backfill) when any match.
  // `gear.bikeId` null = a new bike (form only). Mouse/touch first (D-36).
  import { onMount } from "svelte";
  import Notes from "../lib/Notes.svelte";
  import { dayOf, type Day } from "../lib/analytics";
  import { dateTime } from "../lib/format";
  import { back, reset } from "../lib/stores/router.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { gear, openComponent, refreshGear } from "../lib/stores/gear.svelte";
  import { history, openActivity, refreshHistory } from "../lib/stores/activities.svelte";
  import { SPORTS, shortDate } from "../lib/dashboardView";
  import Segmented from "../lib/Segmented.svelte";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import Tiles from "../lib/Tiles.svelte";
  import WearRow from "../lib/WearRow.svelte";
  import Toggle from "../lib/Toggle.svelte";
  import TaskSheet from "../lib/TaskSheet.svelte";
  import NewComponentSheet from "../lib/NewComponentSheet.svelte";
  import {
    BIKE_KINDS, RIDE_TYPES, amountText, backfillText, bikeBackfill, bikeBackfillPreview, bikeDelete,
    bikeKindLabel, bikeSave, componentKindLabel, componentTree, dayOfMs, dayText, defaultsChanged, defaultsText,
    distText, distUnit, hoursText, kmFrom, kmTo, nonNeg, parentKey, remainingText, rideTypeLabel, tasksOf, worstTask,
    type BackfillPreview, type BikeDefault, type BikeKind, type BikeView, type RideType,
  } from "../lib/wear";

  const units = $derived(settings.prefs.units);
  const today = dayOf();
  const o = $derived(gear.overview);
  const bike = $derived<BikeView | null>(gear.bikeId ? (o?.bikes.find((b) => b.id === gear.bikeId) ?? null) : null);
  const isNew = $derived(gear.bikeId == null);

  // ---- form ----
  let editing = $state(false);
  let fName = $state("");
  let fKind = $state<BikeKind>("road");
  let fNotes = $state("");
  let fStartKm = $state(0);
  let fStartHours = $state(0);
  let fDefaults = $state<Record<RideType, { on: boolean; from: Day }>>(blankDefaults());
  let busy = $state(false);
  let message = $state<string | null>(null);

  function blankDefaults(): Record<RideType, { on: boolean; from: Day }> {
    return { indoor: { on: false, from: today }, road: { on: false, from: today }, gravel: { on: false, from: today }, mtb: { on: false, from: today } };
  }

  function fillForm() {
    const b = bike;
    fName = b?.name ?? "";
    fKind = b?.kind ?? "road";
    fNotes = b?.notes ?? "";
    fStartKm = b ? Math.round(kmTo(b.startKm, units) * 10) / 10 : 0;
    fStartHours = b?.startHours ?? 0;
    const d = blankDefaults();
    for (const x of b?.defaults ?? []) d[x.rideType] = { on: true, from: x.from };
    fDefaults = d;
  }

  function startEdit() {
    fillForm();
    editing = true;
    message = null;
  }

  const formDefaults = (): BikeDefault[] =>
    RIDE_TYPES.filter((r) => fDefaults[r.value].on).map((r) => ({ rideType: r.value, from: fDefaults[r.value].from }));
  const valid = $derived(fName.trim().length > 0 && fName.trim().length <= 60);

  /** A new bike of kind indoor/road/gravel/mtb is offered as the default for that type. */
  function pickKind(k: BikeKind) {
    if (isNew && k !== "other" && !RIDE_TYPES.some((r) => fDefaults[r.value].on)) fDefaults[k].on = true;
    fKind = k;
  }

  // ---- backfill prompt ----
  let backfill = $state<{ preview: BackfillPreview; defaults: BikeDefault[]; id: string } | null>(null);

  async function save() {
    if (busy || !valid) return;
    busy = true;
    message = null;
    try {
      const defaults = formDefaults();
      const changed = defaultsChanged(bike?.defaults ?? [], defaults);
      const saved = await bikeSave({
        id: bike?.id ?? null,
        name: fName.trim(),
        kind: fKind,
        notes: fNotes.trim() || null,
        startKm: kmFrom(nonNeg(fStartKm), units),
        startHours: nonNeg(fStartHours),
        defaults,
        retiredAt: bike?.retiredAt ?? null,
      });
      await refreshGear();
      gear.bikeId = saved.id;
      editing = false;
      if (changed && defaults.length) {
        const preview = await bikeBackfillPreview(saved.id);
        if (preview.unassigned + preview.otherBike > 0) backfill = { preview, defaults, id: saved.id };
      }
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }

  async function runBackfill(overwrite: boolean) {
    if (!backfill || busy) return;
    busy = true;
    try {
      const n = await bikeBackfill(backfill.id, overwrite);
      message = `${n} ride${n === 1 ? "" : "s"} assigned to this bike.`;
      backfill = null;
      await Promise.all([refreshGear(), history.loaded ? refreshHistory() : Promise.resolve()]);
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }

  // ---- retire / delete ----
  let confirmDelete = $state(false);

  async function setRetired(retire: boolean) {
    if (!bike || busy) return;
    busy = true;
    message = null;
    try {
      await bikeSave({
        id: bike.id, name: bike.name, kind: bike.kind, notes: bike.notes, startKm: bike.startKm,
        startHours: bike.startHours, defaults: bike.defaults, retiredAt: retire ? Date.now() : null,
      });
      await refreshGear();
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }

  async function doDelete() {
    if (!bike) return;
    confirmDelete = false;
    try {
      await bikeDelete(bike.id);
      await refreshGear();
      if (history.loaded) refreshHistory();
      goBack();
    } catch (e) {
      message = `Delete failed: ${e}`;
    }
  }

  function goBack() {
    if (!back()) reset("gear");
  }

  /** "Road bike. Default for Indoor, Road." */
  const sub = $derived(!bike ? "" : [
    bike.retiredAt != null ? "Retired" : `${bikeKindLabel(bike.kind)} bike`,
    defaultsText(bike.defaultNow),
    ...bike.defaults.filter((d) => d.from > today).map((d) => `${rideTypeLabel(d.rideType)} from ${dayText(d.from)}`),
  ].filter(Boolean).join(". "));

  // ---- tree, tasks, rides ----
  const tree = $derived(bike && o ? componentTree(o.components, { bike: bike.id }) : []);
  const tasks = $derived(bike && o ? tasksOf(o.tasks, { bike: bike.id }) : []);
  const rides = $derived(
    bike ? history.list.filter((a) => a.bikeId === bike.id).sort((a, b) => b.startTime - a.startTime).slice(0, 5) : [],
  );
  const parentChoices = $derived(
    bike ? [{ key: parentKey({ bike: bike.id }), label: bike.name }, ...tree.map((r) => ({ key: parentKey({ component: r.c.id }), label: `${"– ".repeat(r.depth + 1)}${r.c.name}` }))] : [],
  );

  let taskSheet = $state<{ id: string | null } | null>(null);
  const sheetTask = $derived(taskSheet?.id ? (o?.tasks.find((t) => t.id === taskSheet?.id) ?? null) : null);
  let addingPart = $state(false);


  onMount(() => {
    if (isNew) {
      fillForm();
      editing = true;
    }
    refreshGear();
    if (!history.loaded) refreshHistory();
  });
</script>

{#if editing}
  <PageHead title={isNew ? "New bike" : `Edit ${bike?.name ?? "bike"}`} back="Cancel" onback={() => (isNew ? goBack() : (editing = false))} />
  <section class="card form">
    <div class="grid">
      <label class="field grow">
        <span class="label">Name</span>
        <input type="text" maxlength="60" placeholder="Road bike" bind:value={fName} />
      </label>
      <div class="field">
        <span class="label">Kind</span>
        <Segmented label="Bike kind" value={fKind} onchange={pickKind} options={BIKE_KINDS} />
      </div>
      <label class="field wide">
        <span class="label">Notes</span>
        <textarea rows="2" maxlength="500" bind:value={fNotes} placeholder="Size, groupset, tyre pressure…"></textarea>
      </label>
      <div class="field">
          <span class="label">Used before tracking</span>
          <span class="pair">
            <input type="text" inputmode="decimal" value={fStartKm || ""} placeholder="0"
              onchange={(e) => (fStartKm = nonNeg(Number(e.currentTarget.value.replace(",", "."))))} aria-label="Start distance" />
            <span class="muted">{distUnit(units)}</span>
            <input type="text" inputmode="decimal" value={fStartHours || ""} placeholder="0"
              onchange={(e) => (fStartHours = nonNeg(Number(e.currentTarget.value.replace(",", "."))))} aria-label="Start hours" />
            <span class="muted">h</span>
          </span>
        </div>
    </div>
    <div class="defaults">
      <h2>Default bike for</h2>
      <p class="muted">New rides of these types get this bike. From a date: a newer bike's date takes over from an older one.</p>
      {#each RIDE_TYPES as r (r.value)}
        <div class="drow">
          <div class="grow"><Toggle leading label={`${r.label} rides`} checked={fDefaults[r.value].on} onchange={(v) => (fDefaults[r.value].on = v)} /></div>
          {#if fDefaults[r.value].on}
            <label class="pair"><span class="muted">from</span>
              <input type="date" value={fDefaults[r.value].from} onchange={(e) => { const v = e.currentTarget.value; if (v) fDefaults[r.value].from = v; }} />
            </label>
          {/if}
        </div>
      {/each}
    </div>
    {#if message}<p class="error">{message}</p>{/if}
    <div class="actions">
      <button onclick={() => (isNew ? goBack() : (editing = false))}>Cancel</button>
      <button class="primary" disabled={busy || !valid} onclick={save}>{isNew ? "Add bike" : "Save"}</button>
    </div>
  </section>
{:else if bike}
  <PageHead title={bike.name} {sub} back="Back to Gear" onback={goBack}>
    {#snippet actions()}
      <button onclick={startEdit}>Edit</button>
      <MenuButton label="Retire or delete this bike" items={[
        bike.retiredAt != null
          ? { label: "Bring back into use", disabled: busy, onclick: () => setRetired(false) }
          : { label: "Retire, keep its history", disabled: busy, onclick: () => setRetired(true) },
        { label: "Delete bike…", danger: true, onclick: () => (confirmDelete = true) },
      ]} />
    {/snippet}
  </PageHead>
  {#if message}<p class="muted msg" role="status">{message}</p>{/if}
  <Tiles label="Use" items={[
    { label: "Distance", value: distText(bike.usage.km, units) },
    { label: "Time", value: hoursText(bike.usage.hours) },
    { label: "Rides", value: String(bike.usage.rides) },
    { label: "Ride days", value: String(bike.usage.daysUsed) },
    { label: "Last ride", value: bike.usage.lastRide ? shortDate(dayOfMs(bike.usage.lastRide)) : "None" },
  ]} />
  <Notes text={bike.notes} />

  <div class="cols">
    <section>
      <div class="sh"><h2>Parts</h2><button class="add" onclick={() => (addingPart = true)}><Icon name="plus" size={18} />Add part</button></div>
      {#each tree as r (r.c.id)}
        {@const w = o ? worstTask(o.tasks, { component: r.c.id }) : null}
        <WearRow name={r.c.name} depth={r.depth} task={w}
          sub={w ? `${w.name} every ${amountText(w.interval.value, w.interval.unit, units)}, ${remainingText(w, units)}` : `${componentKindLabel(r.c.kind)}, no task`}
          amount={w ? amountText(w.used, w.interval.unit, units) : r.c.sinceInstall ? distText(r.c.sinceInstall.km, units) : ""}
          onclick={() => openComponent(r.c.id)} />
      {:else}
        <p class="muted none">No parts yet. Add the ones you want to track: chain, tyres, wheels…</p>
      {/each}
    </section>
    <div>
      <section>
        <div class="sh"><h2>Bike tasks</h2><button class="add" onclick={() => (taskSheet = { id: null })}><Icon name="plus" size={18} />Add task</button></div>
        {#each tasks as t (t.id)}
          <WearRow name={t.name} task={t} sub={`Every ${amountText(t.interval.value, t.interval.unit, units)}, ${remainingText(t, units)}`} amount={amountText(t.used, t.interval.unit, units)} onclick={() => (taskSheet = { id: t.id })} />
        {:else}
          <p class="muted none">None. A part's own tasks, like waxing the chain, are on the part.</p>
        {/each}
      </section>
      <section>
        <div class="sh"><h2>Recent rides</h2></div>
        {#if rides.length}
          <div class="group">
            {#each rides as a (a.id)}
              <button class="line" onclick={() => openActivity(a)}>
                <span><b>{a.name}</b><span class="muted">{dateTime(a.startTime)}, {(SPORTS[a.sport] ?? a.sport).toLowerCase()}</span></span>
                <b class="n">{a.distanceM != null ? distText(a.distanceM / 1000, units) : ""}</b>
              </button>
            {/each}
          </div>
        {:else}
          <p class="muted none">No rides on this bike yet.</p>
        {/if}
      </section>
    </div>
  </div>
{:else if gear.loaded}
  <PageHead title="Bike" back="Back to Gear" onback={goBack} />
  <p class="muted">This bike is not available.</p>
{/if}

{#if backfill}
  {@const p = backfill.preview}
  <Dialog title="Assign past rides?" keep="Only new rides" confirm={p.unassigned ? `Assign ${p.unassigned}` : undefined} {busy}
    onclose={() => (backfill = null)} onconfirm={() => runBackfill(false)}>
    {#if p.unassigned}
      <p>{backfillText(p.unassigned, backfill.defaults)} {p.unassigned === 1 ? "has" : "have"} no bike.</p>
      {#if p.otherBike}<p>{p.otherBike} more {p.otherBike === 1 ? "is" : "are"} set to another bike.</p>{/if}
    {:else}
      <p>{backfillText(p.otherBike, backfill.defaults)} {p.otherBike === 1 ? "is" : "are"} set to another bike.</p>
    {/if}
    {#if p.otherBike}
      <button class="both" disabled={busy} onclick={() => runBackfill(true)}>{p.unassigned ? `Assign all ${p.unassigned + p.otherBike}, also from the other bike` : `Move ${p.otherBike} to this bike`}</button>
    {/if}
  </Dialog>
{/if}

{#if confirmDelete && bike}
  <Dialog title={`Delete ${bike.name}?`} keep="Keep it" confirm="Delete" danger onclose={() => (confirmDelete = false)} onconfirm={doDelete}>
    <p>Its rides stay in History without a bike, its parts become spares and its tasks are deleted. Retire it instead to keep its history.</p>
  </Dialog>
{/if}

{#if taskSheet && bike}
  <TaskSheet task={sheetTask} target={{ bike: bike.id }} targetName={bike.name}
    onclose={() => (taskSheet = null)} onchanged={(id) => { if (id && taskSheet) taskSheet = { id }; refreshGear(); }} />
{/if}
{#if addingPart && bike}
  <NewComponentSheet {parentChoices} onclose={() => (addingPart = false)}
    oncreated={() => { addingPart = false; refreshGear(); }} />
{/if}

<style>
  .cols { display: grid; grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr); gap: 0 24px; align-items: start; margin-top: 12px; }
  section { display: flex; flex-direction: column; gap: 6px; margin-bottom: 22px; }
  .sh { display: flex; align-items: center; justify-content: space-between; min-height: 48px; }
  h2 { margin: 0; font-size: 1.06rem; font-weight: 600; }
  .add { display: inline-flex; align-items: center; gap: 8px; min-height: 44px; padding: 0 12px; background: transparent; font-weight: 600; }
  .group { display: flex; flex-direction: column; gap: 3px; border-radius: 22px; overflow: hidden; }
  .line { display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 64px; box-sizing: border-box; padding: 8px 18px; border-radius: 6px; background: var(--low); text-align: left; font-weight: 400; }
  .line > span:first-child { min-width: 0; display: grid; }
  .line b { font-weight: 600; overflow-wrap: anywhere; }
  .line .muted { font-size: 0.92rem; }
  .n { flex: none; font-variant-numeric: tabular-nums; }
  .none { margin: 0; padding: 18px; border-radius: 20px; background: var(--low); }
  .msg { margin: 0 0 12px; }
  .form { display: flex; flex-direction: column; gap: 20px; }
  .grid { display: flex; flex-wrap: wrap; gap: 18px 28px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1 1 16rem; }
  .wide { flex: 1 1 100%; }
  .label { color: var(--muted); font-size: 0.9rem; }
  .field input { min-height: 48px; border-radius: 16px; }
  textarea { box-sizing: border-box; width: 100%; font: inherit; color: var(--text); background: var(--high); border: 0; border-radius: 16px; padding: 12px 16px; resize: vertical; }
  .pair { display: flex; align-items: center; gap: 8px; }
  .pair input { width: 6rem; }
  .defaults { display: flex; flex-direction: column; gap: 4px; }
  .defaults p { margin: 0 0 6px; }
  .drow { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 16px; min-height: 56px; }
  .drow input { min-height: 48px; border-radius: 16px; width: 11rem; }
  .both { width: 100%; min-height: 52px; margin-top: 6px; background: var(--highest); }
  .actions { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; }
  .actions button { min-height: 52px; padding: 0 28px; border-radius: 26px; font-weight: 600; }
  .actions button:not(.primary) { background: transparent; }
  @media (max-width: 860px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
