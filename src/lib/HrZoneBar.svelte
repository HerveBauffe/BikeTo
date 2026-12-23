<script lang="ts">
  // The heart-rate zone bar (D-51), under the three HR rows of Settings › You. Dragging a pill only
  // edits a draft; when it differs from the stored zones a line shows what saving re-bins, with
  // Cancel and Save. The (i) at the end of the bar holds the zone method, Reset to defaults and
  // a short explanation; changing the method goes through the same draft.
  import Segmented from "./Segmented.svelte";
  import InfoTip from "./InfoTip.svelte";
  import ZoneBar from "./ZoneBar.svelte";
  import { settings, saveHrZones } from "./stores/settings.svelte";
  import { requestCounter } from "./thresholds";
  import {
    METHODS, anchors, bpmBounds, defaultModel, hrZoneRows, isDefaultModel, previewHrZones, type HrZoneMethod, type HrZoneModel,
  } from "./hrZones";
  import { boundaryRange, changedBoundaries, draftDiffers, hrDomain, setBoundary } from "./zoneBar";

  let { onsaved, onerror }: { onsaved: (note: string) => void; onerror: (message: string) => void } = $props();

  const year = new Date().getFullYear();
  const stored = $derived<HrZoneModel>(settings.hrZones ?? defaultModel());
  const a = $derived(anchors(settings.maxHr, settings.restingHr, settings.lthrBpm, settings.birthYear, year));

  /** The unsaved zones, or null while the bar shows the stored ones. */
  let draft = $state<HrZoneModel | null>(null);
  const model = $derived(draft ?? stored);
  const changed = $derived(draftDiffers(stored, draft));
  const rows = $derived(hrZoneRows(model, a));
  const base = $derived(METHODS.find((x) => x.value === model.method)!.base);

  let saving = $state(false);
  let error = $state<string | null>(null);
  let preview = $state("");
  const counter = requestCounter();

  function move(i: number, bpm: number) {
    if (!a) return;
    const next = setBoundary(model, i, bpm, a, stored);
    draft = draftDiffers(stored, next) ? next : null;
    error = null;
  }

  function setMethod(m: string) {
    const next = defaultModel(m as HrZoneMethod);
    draft = draftDiffers(stored, next) ? next : null;
    error = null;
  }

  const reset = () => setMethod("hrr");

  function cancel() {
    draft = null;
    error = null;
    counter.next();
  }

  // What saving would re-analyse (a late answer to an older draft is dropped).
  $effect(() => {
    const m = draft;
    if (!m || !draftDiffers(stored, m)) {
      preview = "";
      return;
    }
    const n = counter.next();
    previewHrZones(isDefaultModel(m) ? null : m)
      .then((p) => {
        if (!counter.isLatest(n)) return;
        preview = p.count > 0 ? `Re-bins ${p.count} ${p.count === 1 ? "ride" : "rides"} with HR` : "No past ride changes";
      })
      .catch(() => {
        if (counter.isLatest(n)) preview = "";
      });
  });

  async function save() {
    const m = draft;
    if (!m || saving) return;
    saving = true;
    try {
      await saveHrZones(isDefaultModel(m) ? null : m);
      onsaved(preview ? `Saved, ${preview.charAt(0).toLowerCase()}${preview.slice(1)}` : "Saved, HR zones");
      draft = null;
      error = null;
    } catch (e) {
      error = `Not saved: ${e}`;
      onerror(error);
    }
    saving = false;
  }

  const bounds = $derived(a ? bpmBounds(model, a) : []);
  const ranges = $derived(a ? [0, 1, 2, 3].map((i) => boundaryRange(model, i, a)) : []);
</script>

<div class="hrz">
  {#if a}
    <ZoneBar
      zones={rows} {bounds} domain={hrDomain(model, a)} unit="bpm" label="Heart-rate zones" {ranges}
      changed={draft ? changedBoundaries(stored, draft, a) : []} onmove={move}
    >
      {#snippet end()}
        <InfoTip label="Zone method" align="right" wide>
          <Segmented label="Zone method" options={METHODS.map((m) => ({ value: m.value, label: m.label }))} value={model.method} onchange={setMethod} />
          <p>Zones are shares of your {base}. Drag a boundary, or focus it and use the arrow keys, to set it to a whole bpm.</p>
          <button type="button" disabled={draft ? isDefaultModel(draft) : isDefaultModel(stored)} onclick={reset}>Reset to defaults</button>
        </InfoTip>
      {/snippet}
    </ZoneBar>
    {#if settings.hrZones == null && !draft}
      <p class="hint muted">Defaults: % of heart-rate reserve. {#if !settings.restingHr}Set your resting HR for accurate zones: {a.resting} bpm is assumed.{/if}</p>
    {:else if stored.method === "hrr" && !draft && !settings.restingHr}
      <p class="hint muted">Set your resting HR for accurate zones: {a.resting} bpm is assumed.</p>
    {/if}
    {#if changed || error}
      <div class="confirm" role="group" aria-label="Save heart-rate zones">
        <p class="note" class:bad={!!error} role={error ? "alert" : "status"}>{error ?? (preview || "Unsaved zones.")}</p>
        <button onclick={cancel}>Cancel</button>
        <button class="primary" disabled={!changed || saving} onclick={save}>Save</button>
      </div>
    {/if}
  {:else}
    <p class="hint muted">Set your max heart rate (or birth year) to see your zones in bpm.</p>
  {/if}
</div>

<style>
  .hrz { min-width: 0; }
  .hint { font-size: 0.8rem; margin: 0.2rem 0 0.3rem; }
  .confirm { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 0.5rem; margin-top: 0.6rem; }
  .note { flex: 1 1 14rem; margin: 0; font-size: 0.88rem; color: var(--muted); }
  .note.bad { color: var(--bad); }
  .confirm button { padding: 0.45rem 1rem; }
</style>
