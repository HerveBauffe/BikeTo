<script lang="ts">
  // Gear (D-38, D-39): bikes, spare and retired parts on the left; the chosen bike on the right, drawn
  // with its parts shaded by wear, then its maintenance tasks (most worn first, Done on the due ones)
  // and its other parts. The bike and component pages open from here.
  import { onMount } from "svelte";
  import BikeMap from "../lib/BikeMap.svelte";
  import { bikeWear, wearOf, type Wear } from "../lib/bikeMap";
  import Icon from "../lib/Icon.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { gear, openBike, openComponent, refreshGear } from "../lib/stores/gear.svelte";
  import { dateTime } from "../lib/format";
  import TaskSheet from "../lib/TaskSheet.svelte";
  import NewComponentSheet from "../lib/NewComponentSheet.svelte";
  import {
    amountText, barPct, bikeKindLabel, componentKindLabel, componentTree, defaultsText, distText, hoursText, maintenanceDone,
    remainingText, unitValue, worstTask, type BikeView, type TaskView,
  } from "../lib/wear";

  const units = $derived(settings.prefs.units);
  const o = $derived(gear.overview);
  const active = $derived(o?.bikes.filter((b) => b.retiredAt == null) ?? []);
  const retiredBikes = $derived(o?.bikes.filter((b) => b.retiredAt != null) ?? []);
  const spares = $derived(o?.components.filter((c) => c.parent == null && c.retiredAt == null) ?? []);
  const retiredParts = $derived(o?.components.filter((c) => c.retiredAt != null) ?? []);

  const bike = $derived(active.find((b) => b.id === gear.shownId) ?? active.find((b) => b.overdueCount + b.dueCount > 0) ?? active[0] ?? null);
  const wear = $derived(o && bike ? bikeWear(o, bike.id) : null);
  const tasks = $derived(bike ? (o?.tasks ?? []).filter((t) => t.bikeId === bike.id && t.status !== "inactive").sort((a, b) => b.progress - a.progress) : []);
  /** Parts on the bike that no task follows. */
  const untracked = $derived(o && bike ? componentTree(o.components, { bike: bike.id }).filter(({ c }) => !worstTask(o.tasks, { component: c.id })) : []);
  const LEGEND: [Wear, string][] = [["due", "Due now"], ["over", "Over half worn"], ["under", "Under half worn"], ["none", "No task"]];
  const isDue = (t: TaskView) => wearOf(t) === "due";
  const dueCount = (b: BikeView) => b.overdueCount + b.dueCount;

  let openTaskId = $state<string | null>(null);
  const openTask = $derived(openTaskId ? (o?.tasks.find((t) => t.id === openTaskId) ?? null) : null);
  let addingPart = $state(false);
  let busyId = $state<string | null>(null);
  let note = $state<string | null>(null);

  onMount(() => {
    refreshGear();
  });

  /** "Road bike › Rear wheel › Tyre" for a task's target. */
  function where(t: TaskView): string {
    if ("bike" in t.target) return t.targetName;
    const id = t.target.component;
    const c = o?.components.find((x) => x.id === id);
    return c?.path ? `${c.path} › ${t.targetName}` : t.targetName;
  }

  async function doneNow(t: TaskView) {
    if (busyId) return;
    busyId = t.id;
    note = null;
    try {
      await maintenanceDone(t.id, Date.now(), null);
      note = `${t.name}: done today.`;
      await refreshGear();
    } catch (e) {
      note = String(e);
    }
    busyId = null;
  }
</script>

<div class="head">
  <h1>Gear</h1>
  <button class="outline" onclick={() => (addingPart = true)}><Icon name="plus" size={20} />Add spare part</button>
  <button class="tonal" onclick={() => openBike(null)}><Icon name="plus" size={20} />Add bike</button>
</div>
{#if gear.error}<p class="error">{gear.error}</p>{/if}
{#if note}<p class="muted note" role="status">{note}</p>{/if}

{#if gear.loaded && o && !o.bikes.length && !o.components.length}
  <div class="empty">
    <h2>No bikes yet</h2>
    <p class="muted">Add your bikes to track their mileage and hours. Set one as the default for indoor, road, gravel or MTB rides and new rides get it automatically. Then add parts (chain, tyres, wheels…) and maintenance tasks by distance, hours or days.</p>
  </div>
{/if}

<div class="cols">
  <div class="side">
    {#if active.length}
      <section class="stack" aria-label="Bikes">
        {#each active as b (b.id)}
          <button class="bike" class:on={b.id === bike?.id} aria-pressed={b.id === bike?.id} onclick={() => (gear.shownId = b.id)}>
            <span class="top"><b>{b.name}</b>{#if dueCount(b)}<span class="due">{dueCount(b)} due</span>{/if}</span>
            <span class="sub">{defaultsText(b.defaultNow) || `${bikeKindLabel(b.kind)} bike`}</span>
            <span class="odo">{distText(b.usage.km, units)}</span>
          </button>
        {/each}
      </section>
    {/if}
    {#if spares.length}
      <section class="stack" aria-label="Spare parts">
        <h2>Spare parts</h2>
        {#each spares as c (c.id)}
          {@const w = o ? worstTask(o.tasks, { component: c.id }) : null}
          <button class="part" onclick={() => openComponent(c.id)}>
            <span class="sq"><Icon name="wrench" size={20} /></span>
            <span class="ptext"><b>{c.name}</b><span class="muted">{componentKindLabel(c.kind)}, {distText(c.usage.km, units)}</span></span>
            {#if w && isDue(w)}<span class="due">Due</span>{/if}
          </button>
        {/each}
      </section>
    {/if}
    {#if retiredBikes.length || retiredParts.length}
      <details>
        <summary>Retired ({retiredBikes.length + retiredParts.length})</summary>
        <div class="stack">
          {#each retiredBikes as b (b.id)}
            <button class="part" onclick={() => openBike(b.id)}>
              <span class="ptext"><b>{b.name}</b><span class="muted">{bikeKindLabel(b.kind)} bike, {distText(b.usage.km, units)}, retired {dateTime(b.retiredAt)}</span></span>
            </button>
          {/each}
          {#each retiredParts as c (c.id)}
            <button class="part" onclick={() => openComponent(c.id)}>
              <span class="ptext"><b>{c.name}</b><span class="muted">{componentKindLabel(c.kind)}, {distText(c.usage.km, units)}, retired {dateTime(c.retiredAt)}</span></span>
            </button>
          {/each}
        </div>
      </details>
    {/if}
  </div>

  {#if bike && wear}
    <section class="main" aria-label={bike.name}>
      <div class="map">
        <div class="mhead">
          <div class="mname">
            <h2>{bike.name}</h2>
            <span class="muted">{hoursText(bike.usage.hours)}, {bike.usage.rides} ride{bike.usage.rides === 1 ? "" : "s"}{bike.usage.lastRide ? `. Last ride: ${dateTime(bike.usage.lastRide)}` : ""}</span>
          </div>
          <button class="tonal" onclick={() => openBike(bike.id)}>Bike and parts<Icon name="chevron" size={20} /></button>
        </div>
        <div class="draw"><BikeMap {wear} flatBar={bike.kind === "mtb"} /></div>
        <ul class="legend">
          {#each LEGEND as [w, text] (w)}<li><i class={w}></i>{text}</li>{/each}
        </ul>
      </div>

      <div class="tasks">
        {#each tasks as t (t.id)}
          <div class="task">
            <button class="open" onclick={() => (openTaskId = t.id)} title={where(t)}>
              <span class="top"><b>{t.targetName}</b><b class="n">{amountText(t.used, t.interval.unit, units)}</b></span>
              <span class="muted">{t.name} every {amountText(t.interval.value, t.interval.unit, units)}, {remainingText(t, units)}</span>
              <span class="bar"><i class:due={isDue(t)} style:width="{barPct(t.progress)}%"></i></span>
            </button>
            {#if isDue(t)}<button class="tonal done" disabled={busyId === t.id} onclick={() => doneNow(t)} title="Log it as done today">Done</button>{/if}
          </div>
        {:else}
          <p class="muted blank">No maintenance task on this bike yet. Open Bike and parts to add one.</p>
        {/each}
      </div>
      {#if untracked.length}
        <h2 class="sh">Parts without a task</h2>
        <div class="tasks">
          {#each untracked as { c } (c.id)}
            <button class="part" onclick={() => openComponent(c.id)}>
              <span class="ptext"><b>{c.name}</b><span class="muted">{componentKindLabel(c.kind)}, {distText(c.usage.km, units)}</span></span>
              <Icon name="chevron" size={20} />
            </button>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</div>

{#if openTask}
  <TaskSheet task={openTask} target={openTask.target} targetName={where(openTask)}
    onclose={() => (openTaskId = null)} onchanged={() => refreshGear()} />
{/if}
{#if addingPart}
  <NewComponentSheet parentChoices={[]} onclose={() => (addingPart = false)}
    oncreated={(id) => { addingPart = false; refreshGear(); openComponent(id); }} />
{/if}

<style>
  .head { display: flex; flex-wrap: wrap; align-items: center; gap: 12px; margin-bottom: 22px; }
  h1 { margin: 0 auto 0 0; font-size: 2.2rem; }
  h2 { margin: 0; font-size: 1.06rem; font-weight: 600; }
  p { margin: 0; }
  .note { margin-bottom: 12px; }
  .tonal, .outline { display: inline-flex; align-items: center; justify-content: center; gap: 10px; min-height: 48px; padding: 0 20px; font-weight: 600; }
  .tonal { background: var(--secondary-container); color: var(--on-secondary-container); }
  .outline { background: transparent; border: 1px solid var(--outline); }
  .empty { display: grid; gap: 8px; padding: 22px 24px; border-radius: 28px; background: var(--low); }
  .empty p { max-width: 48rem; }

  .cols { display: grid; grid-template-columns: 280px minmax(0, 1fr); gap: 24px; align-items: start; }
  .side { display: grid; gap: 22px; }
  .stack { display: grid; gap: 8px; }
  .bike { display: grid; gap: 2px; padding: 18px 20px; border-radius: 24px; background: var(--low); text-align: left; font-weight: 400; }
  .bike.on { background: var(--primary-container); color: var(--on-primary-container); }
  .top { display: flex; align-items: baseline; justify-content: space-between; gap: 12px; }
  .bike .top b { min-width: 0; font-size: 1.18rem; font-weight: 600; }
  .sub { color: var(--muted); }
  .on .sub { color: inherit; opacity: 0.85; }
  .odo { margin-top: 12px; font-size: 1.6rem; line-height: 1.25; font-weight: 700; font-variant-numeric: tabular-nums; }
  .due { flex: none; padding: 4px 12px; border-radius: 12px; background: var(--warn); color: var(--bg); font-size: 0.82rem; line-height: 1.4; font-weight: 600; }
  .part { display: flex; align-items: center; gap: 14px; min-height: 64px; padding: 10px 16px; border-radius: 20px; background: var(--low); text-align: left; font-weight: 400; }
  .ptext { flex: 1; min-width: 0; display: grid; }
  .part b { font-weight: 600; }
  .part .muted { font-size: 0.88rem; }
  .sq { display: grid; place-items: center; flex: none; width: 44px; height: 44px; border-radius: 14px; background: var(--secondary-container); color: var(--on-secondary-container); }
  details { color: var(--muted); }
  summary { min-height: 44px; padding: 10px 4px; box-sizing: border-box; cursor: pointer; font-weight: 600; }
  details .part { color: var(--text); }

  .main { min-width: 0; }
  .map { padding: 20px 24px 18px; border-radius: 36px; background: var(--low); }
  .mhead { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; }
  .mname { display: grid; min-width: 0; }
  .mname h2 { font-size: 1.6rem; font-weight: 700; }
  .draw { height: clamp(220px, 38vh, 400px); margin-top: 6px; }
  .legend { display: flex; flex-wrap: wrap; justify-content: center; gap: 6px 22px; margin: 10px 0 0; padding: 0; list-style: none; font-size: 0.88rem; }
  .legend li { display: flex; align-items: center; gap: 9px; }
  .legend i { width: 14px; height: 14px; border-radius: 50%; background: var(--highest); }
  .legend .due { padding: 0; background: var(--warn); }
  .legend .over { background: var(--primary); }
  .legend .under { background: color-mix(in srgb, var(--primary) 45%, var(--low)); }
  .tasks { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px; margin-top: 10px; }
  .task { display: flex; align-items: center; border-radius: 16px; background: var(--low); }
  .open { flex: 1; min-width: 0; display: grid; gap: 1px; padding: 13px 18px; border-radius: 16px; background: transparent; text-align: left; font-weight: 400; }
  .open b { font-weight: 600; }
  .n { flex: none; font-variant-numeric: tabular-nums; }
  .open .muted { font-size: 0.88rem; }
  .bar { height: 8px; margin-top: 8px; border-radius: 4px; background: var(--highest); overflow: hidden; }
  .bar i { display: block; height: 100%; border-radius: 4px; background: var(--primary); }
  .bar .due { padding: 0; background: var(--warn); }
  .done { margin-right: 14px; }
  .blank { grid-column: 1 / -1; padding: 14px 18px; border-radius: 16px; background: var(--low); }
  .sh { margin: 22px 0 0; }
  @media (max-width: 1000px) {
    .cols { grid-template-columns: minmax(0, 1fr); }
    .cols, .side { gap: 16px; }
    .side { display: contents; }
    .side > :first-child { order: -1; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); }
    .main { order: 0; }
    .side > :not(:first-child) { order: 1; }
  }
  @media (max-width: 700px) { .tasks { grid-template-columns: minmax(0, 1fr); } }
</style>
