<script lang="ts">
  // One maintenance task (D-38): name, unit, interval and "Last done" (the counting start while
  // the log is empty), then for a saved task: progress, Done (date + note) and the done log with
  // delete. The parent reloads the overview on
  // `onchanged`.
  import { wearOf } from "./bikeMap";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";
  import Stepper from "./Stepper.svelte";
  import { dayOf, type Day } from "./analytics";
  import { settings } from "./stores/settings.svelte";
  import Segmented from "./Segmented.svelte";
  import {
    UNIT_OPTIONS, amountText, barPct, dayOfMs, dayText, maintenanceDelete, maintenanceDone, maintenanceLogDelete,
    maintenanceSave, msOfDay, remainingText, unitSuffix, unitValue, unitValueFrom,
    type IntervalUnit, type Parent, type TaskView,
  } from "./wear";

  let { task, target, targetName, onclose, onchanged }: {
    task: TaskView | null;
    target: Parent;
    targetName: string;
    onclose: () => void;
    /** After a save, done, log delete (the task id) or delete (null). */
    onchanged: (id: string | null) => void;
  } = $props();

  const units = $derived(settings.prefs.units);
  const today = dayOf();

  // svelte-ignore state_referenced_locally
  let name = $state(task?.name ?? "");
  // svelte-ignore state_referenced_locally
  let unit = $state<IntervalUnit>(task?.interval.unit ?? "km");
  // svelte-ignore state_referenced_locally
  let value = $state(task ? round(unitValue(task.interval.value, task.interval.unit, settings.prefs.units)) : 0);
  // svelte-ignore state_referenced_locally
  let since = $state<Day>(task ? dayOfMs(task.since) : today);
  let doneDay = $state<Day>(today);
  let doneNote = $state("");
  let busy = $state(false);
  let message = $state<string | null>(null);
  let confirmDelete = $state(false);

  function round(v: number) {
    return Math.round(v * 10) / 10;
  }

  const dirty = $derived(
    !task ||
      name.trim() !== task.name ||
      unit !== task.interval.unit ||
      Math.abs(value - round(unitValue(task.interval.value, task.interval.unit, units))) > 1e-9 ||
      since !== dayOfMs(task.since),
  );
  const valid = $derived(name.trim().length > 0 && name.trim().length <= 60 && value > 0);
  const log = $derived(task ? [...task.log].reverse() : []);

  async function run(f: () => Promise<void>) {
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

  const save = () => run(async () => {
    // Keep the exact stored instant when the day did not change.
    const sinceMs = task && since === dayOfMs(task.since) ? task.since : msOfDay(since);
    const t = await maintenanceSave({
      id: task?.id ?? null,
      target,
      name: name.trim(),
      interval: { unit, value: unitValueFrom(value, unit, units) },
      since: sinceMs,
    });
    onchanged(t.id);
    if (!task) onclose();
  });

  const done = () => run(async () => {
    if (!task) return;
    const t = await maintenanceDone(task.id, msOfDay(doneDay), doneNote.trim() || null);
    doneNote = "";
    onchanged(t.id);
  });

  const delLog = (logId: string) => run(async () => {
    if (!task) return;
    onchanged((await maintenanceLogDelete(task.id, logId)).id);
  });

  const del = () => run(async () => {
    if (!task) return;
    await maintenanceDelete(task.id);
    onchanged(null);
    onclose();
  });

  /** A press of − or + goes to the next multiple. */
  const STEP: Record<IntervalUnit, number> = { km: 50, hours: 5, days: 10, daysUsed: 5 };
</script>

<Sheet label={task ? task.name : "New task"} {onclose}>
  <div class="body">
    <div class="head">
      <div><h2>{task ? task.name : "New task"}</h2><p class="muted">{targetName}</p></div>
      {#if task && task.status !== "inactive"}<p class="used"><b>{amountText(task.used, task.interval.unit, units)}</b> of {amountText(task.interval.value, task.interval.unit, units)}</p>{/if}
    </div>
    {#if task && task.status !== "inactive"}
      <div class="bar" title={remainingText(task, units)}><i class:due={wearOf(task) === "due"} style:width={`${barPct(task.progress)}%`}></i></div>
    {/if}
    {#if task}
      <div class="mark">
        <label class="field"><span class="label">Done on</span>
          <input type="date" value={doneDay} max={today} onchange={(e) => { const v = e.currentTarget.value; if (v) doneDay = v; }} /></label>
        <label class="field grow"><span class="label">Note</span>
          <input type="text" placeholder="Optional" maxlength="200" bind:value={doneNote} /></label>
        <button class="primary" disabled={busy} onclick={done}><Icon name="check" size={20} />Mark done</button>
      </div>
    {/if}

    <div class="cols">
      <div class="form">
        <label class="field"><span class="label">Name</span>
          <input type="text" maxlength="60" placeholder="Wax chain, bleed brakes…" bind:value={name} /></label>
        <div class="field"><span class="label">Every</span>
          <Segmented label="Counted in" value={unit} onchange={(u) => (unit = u)} options={UNIT_OPTIONS} /></div>
        <Stepper row label="" {value} unit={unitSuffix(unit, units)} width="4rem" onset={(v) => (value = Math.max(0, v))}
          onstep={(d) => (value = Math.max(STEP[unit], (d > 0 ? Math.floor(value / STEP[unit]) + 1 : Math.ceil(value / STEP[unit]) - 1) * STEP[unit]))} />
      </div>
      {#if log.length}
        <div class="field">
          <span class="label">Done before</span>
          <ul>
            {#each log as l (l.id)}
              <li>
                <span><b>{dayText(dayOfMs(l.at))}</b>{#if l.note}<span class="muted">{l.note}</span>{/if}</span>
                <button class="x" aria-label={`Delete ${dayText(dayOfMs(l.at))}`} title="Delete" disabled={busy} onclick={() => delLog(l.id)}><Icon name="trash" size={20} /></button>
              </li>
            {/each}
          </ul>
        </div>
      {:else}
        <label class="field"><span class="label">Counting since</span>
          <input type="date" value={since} max={today} onchange={(e) => { const v = e.currentTarget.value; if (v) since = v; }} />
          <span class="muted hint">The day it was last done, or when you fitted the part.</span></label>
      {/if}
    </div>

    {#if message}<p class="error">{message}</p>{/if}
    <div class="actions">
      {#if task}<button class="del" disabled={busy} onclick={() => (confirmDelete = true)}>Delete task</button>{/if}
      <button class:primary={!task} class:save={!!task} disabled={busy || !valid || !dirty} onclick={save}>{task ? "Save changes" : "Add task"}</button>
    </div>
  </div>
</Sheet>

{#if confirmDelete && task}
  <Dialog title={`Delete ${task.name}?`} keep="Keep it" confirm="Delete" danger {busy} onclose={() => (confirmDelete = false)} onconfirm={del}>
    <p>The task goes, with the days it was done.</p>
  </Dialog>
{/if}

<style>
  .body { display: flex; flex-direction: column; gap: 20px; }
  p { margin: 0; }
  h2 { margin: 0; font-size: 1.62rem; }
  .head { display: flex; justify-content: space-between; align-items: flex-end; gap: 16px; }
  .used { color: var(--muted); font-weight: 500; white-space: nowrap; }
  .used b { color: var(--text); font-size: 2.2rem; line-height: 1.1; font-weight: 700; }
  .bar { height: 12px; margin-top: -6px; border-radius: 6px; background: var(--highest); overflow: hidden; }
  .bar i { display: block; height: 100%; border-radius: 6px; background: var(--primary); }
  .bar i.due { background: var(--warn); }
  .mark { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 12px; padding: 18px; border-radius: 24px; background: var(--primary-container); color: var(--on-primary-container); }
  .mark .label { color: inherit; }
  .mark input { background: var(--low); }
  .mark button { display: inline-flex; align-items: center; gap: 10px; min-height: 52px; padding: 0 26px; border-radius: 26px; font-weight: 600; }
  .cols { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 24px 32px; align-items: start; }
  .form :global(.inline) { justify-content: flex-start; }
  .form { display: flex; flex-direction: column; gap: 16px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1 1 12rem; }
  .label { color: var(--muted); font-size: 0.9rem; }
  .hint { font-size: 0.9rem; }
  .field input { box-sizing: border-box; min-height: 52px; border-radius: 16px; }
  .field input[type="date"] { width: 12rem; }
  ul { display: flex; flex-direction: column; gap: 3px; max-height: 232px; margin: 0; padding: 0; overflow-y: auto; border-radius: 20px; list-style: none; }
  li { flex: none; display: flex; align-items: center; justify-content: space-between; min-height: 56px; padding: 6px 8px 6px 18px; border-radius: 6px; background: var(--mid); }
  li > span { display: grid; min-width: 0; }
  li b { font-weight: 600; }
  .x { display: grid; place-items: center; width: 44px; height: 44px; padding: 0; background: transparent; color: var(--muted); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  .actions button { min-height: 52px; padding: 0 28px; border-radius: 26px; font-weight: 600; }
  .del { margin-right: auto; background: transparent; color: var(--bad); }
  .save { background: var(--secondary-container); color: var(--on-secondary-container); }
  @media (max-width: 700px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
