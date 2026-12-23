<script lang="ts">
  // Add a part (D-38): a new one (name, kind, usage before tracking), or a spare taken from the
  // shelf, installed in one of `parentChoices` from a date. With no choices it is created as a
  // spare.
  import Sheet from "./Sheet.svelte";
  import { dayOf, type Day } from "./analytics";
  import { settings } from "./stores/settings.svelte";
  import { gear } from "./stores/gear.svelte";
  import Segmented from "./Segmented.svelte";
  import {
    COMPONENT_KINDS, componentInstall, componentKindLabel, componentSave, distUnit, kmFrom, msOfDay, nonNeg,
    parentOfKey, type ComponentKind,
  } from "./wear";

  let { parentChoices, initialParent = null, onclose, oncreated }: {
    /** Where it can go: `{key: parentKey(p), label}`; empty = a spare part. */
    parentChoices: { key: string; label: string }[];
    initialParent?: string | null;
    onclose: () => void;
    /** The new (or installed spare) component's id. */
    oncreated: (id: string) => void;
  } = $props();

  const units = $derived(settings.prefs.units);
  const today = dayOf();
  const spares = $derived(gear.overview?.components.filter((c) => c.parent == null && c.retiredAt == null) ?? []);
  const installing = $derived(parentChoices.length > 0);

  let mode = $state<"new" | "spare">("new");
  let name = $state("");
  let kind = $state<ComponentKind>("chain");
  let startKm = $state(0);
  let startHours = $state(0);
  // svelte-ignore state_referenced_locally
  let where = $state(initialParent ?? parentChoices[0]?.key ?? "");
  let day = $state<Day>(today);
  let spareId = $state("");
  let busy = $state(false);
  let message = $state<string | null>(null);

  const valid = $derived(
    mode === "new" ? name.trim().length > 0 && name.trim().length <= 60 : !!spareId && !!where,
  );

  const num = (e: Event) => {
    const n = Number((e.currentTarget as HTMLInputElement).value.replace(",", "."));
    return nonNeg(n);
  };

  async function submit() {
    if (busy || !valid) return;
    busy = true;
    message = null;
    try {
      const parent = installing ? parentOfKey(where) : null;
      const at = msOfDay(day);
      if (mode === "spare") {
        const c = await componentInstall(spareId, parent, at);
        oncreated(c.id);
      } else {
        const c = await componentSave({
          id: null, name: name.trim(), kind, notes: null,
          startKm: kmFrom(startKm, units), startHours,
          parent, at: parent ? at : null,
        });
        oncreated(c.id);
      }
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }
</script>

<Sheet label="Add a part" {onclose}>
  <div class="form">
    <h2>{installing ? "Add a part" : "Add a spare part"}</h2>
    {#if installing && spares.length}
      <Segmented label="New or spare" value={mode} onchange={(m) => (mode = m)}
        options={[{ value: "new", label: "New part" }, { value: "spare", label: `From spares (${spares.length})` }]} />
    {/if}
    <div class="grid">
      {#if mode === "new"}
        <label class="field grow">
          <span class="label">Name</span>
          <input type="text" maxlength="60" placeholder="KMC X11 chain, rear wheel…" bind:value={name} />
        </label>
        <label class="field">
          <span class="label">Kind</span>
          <select bind:value={kind}>
            {#each COMPONENT_KINDS as k (k.value)}<option value={k.value}>{k.label}</option>{/each}
          </select>
        </label>
        <div class="field">
          <span class="label">Used before tracking</span>
          <span class="pair">
            <input type="text" inputmode="decimal" value={startKm || ""} placeholder="0" onchange={(e) => (startKm = num(e))} aria-label="Start distance" />
            <span class="muted">{distUnit(units)}</span>
            <input type="text" inputmode="decimal" value={startHours || ""} placeholder="0" onchange={(e) => (startHours = num(e))} aria-label="Start hours" />
            <span class="muted">h</span>
          </span>
        </div>
      {:else}
        <label class="field grow">
          <span class="label">Spare part</span>
          <select bind:value={spareId}>
            <option value="" disabled>Choose a part…</option>
            {#each spares as s (s.id)}<option value={s.id}>{s.name} ({componentKindLabel(s.kind)})</option>{/each}
          </select>
        </label>
      {/if}
      {#if installing}
        <label class="field">
          <span class="label">Install on</span>
          <select bind:value={where}>
            {#each parentChoices as p (p.key)}<option value={p.key}>{p.label}</option>{/each}
          </select>
        </label>
        <label class="field">
          <span class="label">Installed on</span>
          <input type="date" value={day} max={today} onchange={(e) => { const v = e.currentTarget.value; if (v) day = v; }} />
        </label>
      {/if}
    </div>
    {#if message}<p class="error">{message}</p>{/if}
    <div class="actions">
      <button onclick={onclose}>Cancel</button>
      <button class="primary" disabled={busy || !valid} onclick={submit}>{mode === "spare" ? "Install" : "Add part"}</button>
    </div>
  </div>
</Sheet>

<style>
  h2 { margin: 0; font-size: 1.62rem; }
  .form { display: flex; flex-direction: column; gap: 20px; }
  .grid { display: flex; flex-wrap: wrap; gap: 18px 28px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1 1 16rem; }
  .label { color: var(--muted); font-size: 0.9rem; }
  .field input, .field select { min-height: 48px; border-radius: 16px; }
  .pair { display: flex; align-items: center; gap: 8px; }
  .pair input { width: 6rem; }
  .actions { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; }
  .actions button { min-height: 52px; padding: 0 28px; border-radius: 26px; font-weight: 600; }
  .actions button:not(.primary) { background: transparent; }
</style>
