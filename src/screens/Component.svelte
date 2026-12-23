<script lang="ts">
  // One part (D-38): use, its tasks and what was done, where it was (editable), parts inside it,
  // Replace and Move; Take off, Retire and Delete are in the menu. Mouse/touch first (D-36).
  import { onMount } from "svelte";
  import { dayOf, type Day } from "../lib/analytics";
  import { dateTime } from "../lib/format";
  import { back, reset } from "../lib/stores/router.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { gear, openComponent, refreshGear } from "../lib/stores/gear.svelte";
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
    COMPONENT_KINDS, amountText, componentDelete, componentInstall, componentKindLabel, componentReplace,
    componentRetire, componentSave, componentSetInstalls, dayOfMs, dayText, distText, distUnit, hoursText, kmFrom, kmTo, maintenanceDone,
    msOfDay, nonNeg, parentKey, parentName, parentOfKey, remainingText, subtreeIds, tasksOf, worstTask,
    type ComponentKind, type ComponentView, type Install, type TaskView,
  } from "../lib/wear";

  const units = $derived(settings.prefs.units);
  const today = dayOf();
  const o = $derived(gear.overview);
  const c = $derived<ComponentView | null>(o?.components.find((x) => x.id === gear.componentId) ?? null);
  const bike = $derived(c?.bikeId ? (o?.bikes.find((b) => b.id === c.bikeId) ?? null) : null);
  const children = $derived(c && o ? o.components.filter((x) => c.childIds.includes(x.id)) : []);
  const tasks = $derived(c && o ? tasksOf(o.tasks, { component: c.id }) : []);
  const where = $derived(c && o ? (c.parent ? parentName(c.parent, o) : "Spare") : "");
  /** Bikes and parts it can go into (not itself or anything inside it, nothing retired). */
  const destinations = $derived.by(() => {
    if (!c || !o) return [];
    const inside = subtreeIds(o.components, c.id);
    return [
      ...o.bikes.filter((b) => b.retiredAt == null).map((b) => ({ key: parentKey({ bike: b.id }), label: b.name })),
      ...o.components
        .filter((x) => x.retiredAt == null && !inside.has(x.id))
        .map((x) => ({ key: parentKey({ component: x.id }), label: x.path ? `${x.path} › ${x.name}` : `${x.name} (spare)` })),
    ];
  });
  /** For the history editor: every bike and other part, retired ones too. */
  const anyParent = $derived.by(() => {
    if (!c || !o) return [];
    return [
      ...o.bikes.map((b) => ({ key: parentKey({ bike: b.id }), label: b.name })),
      ...o.components.filter((x) => x.id !== c.id).map((x) => ({ key: parentKey({ component: x.id }), label: x.path ? `${x.path} › ${x.name}` : x.name })),
    ];
  });

  let busy = $state(false);
  let message = $state<string | null>(null);

  function goBack() {
    if (!back()) reset("gear");
  }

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

  // ---- edit ----
  let editing = $state(false);
  let fName = $state("");
  let fKind = $state<ComponentKind>("other");
  let fNotes = $state("");
  let fStartKm = $state(0);
  let fStartHours = $state(0);

  function startEdit() {
    if (!c) return;
    fName = c.name;
    fKind = c.kind;
    fNotes = c.notes ?? "";
    fStartKm = Math.round(kmTo(c.startKm, units) * 10) / 10;
    fStartHours = c.startHours;
    editing = true;
  }

  const saveEdit = () => run(async () => {
    if (!c) return;
    await componentSave({
      id: c.id, name: fName.trim(), kind: fKind, notes: fNotes.trim() || null,
      startKm: kmFrom(nonNeg(fStartKm), units), startHours: nonNeg(fStartHours), parent: null, at: null,
    });
    editing = false;
    await refreshGear();
  });

  // ---- install history ----
  interface Row { parent: string; from: Day; to: Day | ""; orig: Install | null }
  let rows = $state<Row[] | null>(null);

  function editHistory() {
    if (!c) return;
    rows = c.installs.map((i) => ({ parent: parentKey(i.parent), from: dayOfMs(i.from), to: i.to == null ? "" : dayOfMs(i.to), orig: i }));
  }

  const keep = (day: Day, orig: number | null | undefined) => (orig != null && dayOfMs(orig) === day ? orig : msOfDay(day));

  const saveHistory = () => run(async () => {
    if (!c || !rows) return;
    const installs: Install[] = [];
    for (const r of rows) {
      const parent = parentOfKey(r.parent);
      if (!parent) throw new Error("Pick where each install was.");
      installs.push({ parent, from: keep(r.from, r.orig?.from), to: r.to === "" ? null : keep(r.to, r.orig?.to) });
    }
    installs.sort((a, b) => a.from - b.from);
    await componentSetInstalls(c.id, installs);
    rows = null;
    await refreshGear();
  });

  // ---- actions ----
  type Action = "move" | "remove" | "replace" | "retire" | "delete";
  let action = $state<Action | null>(null);
  let aDay = $state<Day>(today);
  let aDest = $state("");
  let aName = $state("");
  let aCopy = $state(true);

  function openAction(a: Action) {
    action = a;
    aDay = today;
    aDest = destinations.find((d) => d.key !== parentKey(c?.parent ?? null))?.key ?? "";
    aName = c?.name ?? "";
    aCopy = true;
    message = null;
  }

  const doAction = () => run(async () => {
    if (!c || !action) return;
    const at = msOfDay(aDay);
    switch (action) {
      case "move": {
        const p = parentOfKey(aDest);
        if (!p) return;
        await componentInstall(c.id, p, at);
        break;
      }
      case "remove":
        await componentInstall(c.id, null, at);
        break;
      case "replace": {
        const n = await componentReplace(c.id, aName.trim(), at, aCopy);
        action = null;
        await refreshGear();
        gear.componentId = n.id;
        return;
      }
      case "retire":
        await componentRetire(c.id, at);
        break;
      case "delete":
        await componentDelete(c.id);
        action = null;
        await refreshGear();
        goBack();
        return;
    }
    action = null;
    await refreshGear();
  });

  /** The button that does it. */
  const ACTION: Record<Action, string> = $derived({
    move: c?.parent ? "Move" : "Install", remove: "Take off", replace: "Replace", retire: "Retire", delete: "Delete",
  });
  const actionTitle = $derived(
    !c || !action ? "" : action === "move" ? `${c.parent ? "Move" : "Install"} ${c.name}` : action === "remove" ? `Take ${c.name} off?` : `${ACTION[action]} ${c.name}?`,
  );
  const menu = $derived([
    ...(c?.retiredAt == null
      ? [...(c?.parent ? [{ label: "Take off, keep as a spare…", onclick: () => openAction("remove") }] : []), { label: "Retire…", onclick: () => openAction("retire") }]
      : []),
    { label: "Delete part…", danger: true, onclick: () => openAction("delete") },
  ]);
  /** "Chain, on Road bike. Its notes." */
  const sub = $derived(!c ? "" : [
    `${componentKindLabel(c.kind)}, ${c.retiredAt != null ? `retired ${dateTime(c.retiredAt)}` : c.parent ? `on ${where}` : "spare"}`,
    c.notes?.trim() ?? "",
  ].filter(Boolean).join(". "));

  /** What was done on its tasks, latest first. */
  const done = $derived(tasks.flatMap((t) => t.log.map((l) => ({ ...l, name: t.name }))).sort((a, b) => b.at - a.at).slice(0, 8));
  const doneNow = (t: TaskView) => run(async () => {
    await maintenanceDone(t.id, Date.now(), null);
    await refreshGear();
  });

  let taskSheet = $state<{ id: string | null } | null>(null);
  const sheetTask = $derived(taskSheet?.id ? (o?.tasks.find((t) => t.id === taskSheet?.id) ?? null) : null);
  let addingPart = $state(false);

  onMount(() => {
    refreshGear();
  });
</script>

{#if c && editing}
  <PageHead title={`Edit ${c.name}`} back="Cancel" onback={() => (editing = false)} />
  <section class="card form">
    <div class="grid">
      <label class="field grow">
        <span class="label">Name</span>
        <input type="text" maxlength="60" bind:value={fName} />
      </label>
      <label class="field">
        <span class="label">Kind</span>
        <select bind:value={fKind}>
          {#each COMPONENT_KINDS as k (k.value)}<option value={k.value}>{k.label}</option>{/each}
        </select>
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
      <label class="field wide">
        <span class="label">Notes</span>
        <textarea rows="2" maxlength="500" bind:value={fNotes}></textarea>
      </label>
    </div>
    {#if message}<p class="error">{message}</p>{/if}
    <div class="actions">
      <button onclick={() => (editing = false)}>Cancel</button>
      <button class="primary" disabled={busy || !fName.trim()} onclick={saveEdit}>Save</button>
    </div>
  </section>
{:else if c}
  <PageHead title={c.name} {sub} back={`Back to ${bike?.name ?? "Gear"}`} onback={goBack}>
    {#snippet actions()}
      <button onclick={startEdit}>Edit</button>
      <MenuButton label="Remove, retire or delete this part" items={menu} />
    {/snippet}
  </PageHead>
  {#if message && !action}<p class="error msg">{message}</p>{/if}
  <Tiles label="Use" items={[
    { label: "Distance", value: distText(c.usage.km, units) },
    { label: "Time", value: hoursText(c.usage.hours) },
    { label: "Rides", value: String(c.usage.rides) },
    ...(c.sinceInstall ? [{ label: "Since installed", value: distText(c.sinceInstall.km, units), sub: hoursText(c.sinceInstall.hours) }] : []),
  ]} />

  <div class="cols">
    <div>
      <section>
        <div class="sh"><h2>Tasks</h2><button class="add" onclick={() => (taskSheet = { id: null })}><Icon name="plus" size={18} />Add task</button></div>
        {#each tasks as t (t.id)}
          <WearRow name={t.name} task={t} {busy} sub={`Every ${amountText(t.interval.value, t.interval.unit, units)}, ${remainingText(t, units)}`} amount={amountText(t.used, t.interval.unit, units)}
            onclick={() => (taskSheet = { id: t.id })} ondone={t.status === "inactive" ? undefined : () => doneNow(t)} />
        {:else}
          <p class="muted none">None yet. For example, wax every 300 {distUnit(units)} or replace at 3000 {distUnit(units)}.</p>
        {/each}
      </section>
      {#if done.length}
        <section>
          <div class="sh"><h2>Done before</h2></div>
          <div class="group">
            {#each done as l (l.id)}<div class="line"><span><b>{l.name}</b><span class="muted">{dayText(dayOfMs(l.at))}{l.note ? `, ${l.note}` : ""}</span></span></div>{/each}
          </div>
        </section>
      {/if}
    </div>
    <div>
      <section>
        <div class="sh"><h2>Where it was</h2>{#if !rows}<button class="add" onclick={editHistory}>Edit</button>{/if}</div>
        {#if rows}
          <div class="group">
            {#each rows as r, i (i)}
              <div class="hedit">
                <select bind:value={r.parent} aria-label="Installed on">
                  <option value="" disabled>Where…</option>
                  {#each anyParent as p (p.key)}<option value={p.key}>{p.label}</option>{/each}
                </select>
                <button class="x" aria-label="Remove this line" title="Remove" onclick={() => rows?.splice(i, 1)}><Icon name="trash" size={20} /></button>
                <label><span class="label">From</span><input type="date" value={r.from} max={today} onchange={(e) => { const v = e.currentTarget.value; if (v) r.from = v; }} /></label>
                <label><span class="label">To</span><input type="date" value={r.to} max={today} onchange={(e) => (r.to = e.currentTarget.value)} /></label>
              </div>
            {/each}
          </div>
          <p class="muted hint">Leave the last end date empty if it is still there.</p>
          <div class="actions">
            <button class="add" onclick={() => rows?.push({ parent: anyParent[0]?.key ?? "", from: today, to: "", orig: null })}><Icon name="plus" size={18} />Add</button>
            <button onclick={() => (rows = null)}>Cancel</button>
            <button class="primary" disabled={busy} onclick={saveHistory}>Save</button>
          </div>
        {:else if c.installs.length}
          <div class="group">
            {#each [...c.installs].reverse() as i, n (n)}
              <div class="line"><span><b>{o ? parentName(i.parent, o) : ""}</b><span class="muted">{i.to == null ? `Since ${dayText(dayOfMs(i.from))}` : `${dayText(dayOfMs(i.from))} to ${dayText(dayOfMs(i.to))}`}</span></span></div>
            {/each}
          </div>
        {:else}
          <p class="muted none">Never installed.</p>
        {/if}
      </section>
      {#if children.length || c.retiredAt == null}
        <section>
          <div class="sh"><h2>Parts inside</h2>{#if c.retiredAt == null}<button class="add" onclick={() => (addingPart = true)}><Icon name="plus" size={18} />Add part</button>{/if}</div>
          {#each children as k (k.id)}
            {@const w = o ? worstTask(o.tasks, { component: k.id }) : null}
            <WearRow name={k.name} task={w} onclick={() => openComponent(k.id)}
              sub={w ? `${w.name} every ${amountText(w.interval.value, w.interval.unit, units)}, ${remainingText(w, units)}` : `${componentKindLabel(k.kind)}, no task`}
              amount={w ? amountText(w.used, w.interval.unit, units) : k.sinceInstall ? distText(k.sinceInstall.km, units) : ""} />
          {:else}
            <p class="muted none">None. A wheel, for example, holds a tyre and a tube.</p>
          {/each}
        </section>
      {/if}
      {#if c.retiredAt == null}
        <div class="acts">
          <button class="primary" onclick={() => openAction("replace")}>Replace</button>
          <button onclick={() => openAction("move")} disabled={!destinations.length}>{c.parent ? "Move" : "Install on a bike"}</button>
        </div>
      {/if}
    </div>
  </div>
{:else if gear.loaded}
  <PageHead title="Part" back="Back to Gear" onback={goBack} />
  <p class="muted">This part is not available.</p>
{/if}

{#if action && c}
  <Dialog title={actionTitle} keep="Cancel" confirm={ACTION[action]} danger={action === "delete"}
    busy={busy || (action === "move" && !aDest) || (action === "replace" && !aName.trim())} onclose={() => (action = null)} onconfirm={doAction}>
    <div class="ask">
      {#if action === "delete"}
        <p>Its tasks are deleted and parts inside it become spares. Retire it instead to keep its history.</p>
      {:else}
        {#if action === "retire"}<p>It leaves {c.parent ? "the bike" : "the spares"} and keeps its history.</p>{/if}
        {#if action === "move"}
          <label class="field">
            <span class="label">To</span>
            <select bind:value={aDest}>
              {#each destinations as d (d.key)}<option value={d.key}>{d.label}</option>{/each}
            </select>
          </label>
        {/if}
        {#if action === "replace"}
          <p>The old one is retired and the new one takes its place{children.length ? ", with the parts inside" : ""}.</p>
          <label class="field">
            <span class="label">New part's name</span>
            <input type="text" maxlength="60" bind:value={aName} />
          </label>
          <Toggle label="Copy its tasks" hint="Counting starts again on that day" checked={aCopy} onchange={(v) => (aCopy = v)} />
        {/if}
        <label class="field">
          <span class="label">On</span>
          <input type="date" value={aDay} max={today} onchange={(e) => { const v = e.currentTarget.value; if (v) aDay = v; }} />
        </label>
      {/if}
      {#if message}<p class="error">{message}</p>{/if}
    </div>
  </Dialog>
{/if}

{#if taskSheet && c}
  <TaskSheet task={sheetTask} target={{ component: c.id }} targetName={c.path ? `${c.name}, on ${c.path}` : c.name}
    onclose={() => (taskSheet = null)} onchanged={(id) => { if (id && taskSheet) taskSheet = { id }; refreshGear(); }} />
{/if}
{#if addingPart && c}
  <NewComponentSheet parentChoices={[{ key: parentKey({ component: c.id }), label: c.name }]} onclose={() => (addingPart = false)}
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
  .none { margin: 0; padding: 18px; border-radius: 20px; background: var(--low); }
  .msg { margin: 0 0 12px; }
  .form { display: flex; flex-direction: column; gap: 20px; }
  .grid { display: flex; flex-wrap: wrap; gap: 18px 28px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1 1 16rem; }
  .wide { flex: 1 1 100%; }
  .label { color: var(--muted); font-size: 0.9rem; }
  .field input, .field select { min-height: 48px; border-radius: 16px; }
  textarea { box-sizing: border-box; width: 100%; font: inherit; color: var(--text); background: var(--high); border: 0; border-radius: 16px; padding: 12px 16px; resize: vertical; }
  .pair { display: flex; align-items: center; gap: 8px; }
  .pair input { width: 6rem; }
  .actions { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; }
  .actions button { min-height: 52px; padding: 0 28px; border-radius: 26px; font-weight: 600; }
  .actions button:not(.primary) { background: transparent; }
  .actions .add { margin-right: auto; padding: 0 16px; }
  .hint { margin: 4px 0; font-size: 0.92rem; }
  .hedit { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 48px; gap: 10px; padding: 14px 18px; border-radius: 6px; background: var(--low); }
  .hedit select { grid-column: 1 / 3; }
  .hedit select, .hedit input { box-sizing: border-box; width: 100%; min-height: 48px; border-radius: 16px; }
  .hedit label { display: grid; gap: 4px; }
  .x { display: grid; place-items: center; width: 48px; height: 48px; padding: 0; background: transparent; color: var(--bad); }
  .acts { display: flex; gap: 4px; }
  .acts button { flex: 1; min-height: 56px; border-radius: 8px; font-weight: 600; }
  .acts button:not(.primary) { background: var(--secondary-container); color: var(--on-secondary-container); }
  .acts button:first-child { border-radius: 28px 8px 8px 28px; }
  .acts button:last-child { border-radius: 8px 28px 28px 8px; }
  .ask { display: flex; flex-direction: column; gap: 14px; color: var(--text); }
  .ask p { margin: 0; color: var(--muted); }
  .ask input[type="date"] { width: 12rem; }
  @media (max-width: 860px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
