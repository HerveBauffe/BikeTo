<script lang="ts">
  // The Calendar's History view: saved activities, newest first, grouped by week or month with the
  // newest group open (D-40), and filtered by type, bike and year.
  // "Import FIT" (above the list) picks .fit files and imports them
  // (D-33); the report stays until the next import.
  // Select mode (D-38, mouse/touch first): tapping cycling rides selects them; the bar offers
  // "Set bike…" and "Set type…" (Indoor / Road / Gravel / MTB) for the selection.
  import { onMount } from "svelte";
  import { dateTime, num } from "../lib/format";
  import { rpeLabel } from "../lib/rpe";
  import { activityLoad, dayOf, importPick, importSummary, type ImportReport } from "../lib/analytics";
  import { NO_FILTER, filterHistory, groupHistory, historyYears, type HistoryBy, type HistoryGroup, type HistoryType } from "../lib/historyView";
  import { durationText } from "../lib/calendarView";
  import { WEEKDAYS } from "../lib/plan";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import { SPORTS } from "../lib/dashboardView";
  import { assignBike, assignSport, history, openActivity, refreshHistory } from "../lib/stores/activities.svelte";
  import { bikeName, gear, refreshGear } from "../lib/stores/gear.svelte";
  import { closeOnEscape } from "../lib/escape";
  import { RIDE_TYPES, isCycling, rideTypeLabel, rideTypeOfSport, sportOfRideType, type RideType } from "../lib/wear";
  import type { Activity } from "../lib/activities";
  import { garminBadge } from "../lib/garmin";
  import { onGarminSynced } from "../lib/stores/garmin.svelte";

  let importing = $state(false);
  let report = $state<ImportReport | null>(null);
  let importError = $state<string | null>(null);

  async function doImport() {
    if (importing) return;
    importing = true;
    importError = null;
    try {
      const r = await importPick();
      // Cancelled: nothing to report.
      report = r.imported.length || r.duplicates.length || r.failed.length ? r : null;
      if (r.imported.length) await refreshHistory();
    } catch (e) {
      importError = `Import failed: ${e}`;
    }
    importing = false;
  }

  // ---- groups and filters ----
  const TYPES: { value: HistoryType; label: string }[] = [
    { value: "all", label: "All" }, { value: "indoor", label: "Indoor" }, { value: "outdoor", label: "Outdoor" }, { value: "other", label: "Other" },
  ];
  const list = $derived(filterHistory(history.list, history.filter));
  const groups = $derived(groupHistory(list, history.by, dayOf()));
  const years = $derived(historyYears(history.list));
  const filtered = $derived(history.filter.type !== "all" || history.filter.bike !== "all" || history.filter.year !== "all");
  const isOpen = (g: HistoryGroup, i: number) => history.open[g.key] ?? i === 0;
  const toggle = (g: HistoryGroup, i: number) => (history.open[g.key] = !isOpen(g, i));
  function regroup(by: HistoryBy) {
    history.by = by;
    history.shown = 12;
  }
  /** "Indoor, Road bike, from Garmin". */
  function about(a: Activity, cyc: boolean): string {
    const type = rideTypeOfSport(a.sport);
    const bike = cyc && gear.overview ? bikeName(a.bikeId) ?? (a.bikeId ? "unknown bike" : "no bike") : null;
    const badge = garminBadge(a);
    return [type ? rideTypeLabel(type) : SPORTS[a.sport] ?? a.sport, bike, badge === "garmin" ? "from Garmin" : badge ? "also on Garmin" : null].filter(Boolean).join(", ");
  }
  const clearFilter = () => (history.filter = { ...NO_FILTER });

  // ---- select mode ----
  let selecting = $state(false);
  let selected = $state<Set<string>>(new Set());
  let picker = $state<"bike" | "type" | null>(null);
  let bulkBusy = $state(false);
  let bulkNote = $state<string | null>(null);
  const cyclingIds = $derived(list.filter((a) => isCycling(a.sport)).map((a) => a.id));
  const picked = $derived(cyclingIds.filter((id) => selected.has(id)));
  const bikes = $derived((gear.overview?.bikes ?? []).filter((b) => b.retiredAt == null));
  const retiredBikes = $derived((gear.overview?.bikes ?? []).filter((b) => b.retiredAt != null));
  const rides = (n: number) => `${n} ride${n === 1 ? "" : "s"}`;

  function toggleSelecting() {
    selecting = !selecting;
    selected = new Set();
    bulkNote = null;
  }

  function onRow(a: Activity) {
    if (!selecting) {
      history.returnScroll = window.scrollY;
      openActivity(a);
      return;
    }
    if (!isCycling(a.sport)) return;
    const next = new Set(selected);
    if (next.has(a.id)) next.delete(a.id);
    else next.add(a.id);
    selected = next;
  }

  async function bulk(f: () => Promise<number>, what: string) {
    if (bulkBusy) return;
    bulkBusy = true;
    picker = null;
    try {
      const n = await f();
      bulkNote = `${rides(n)} ${what}.`;
      refreshGear(true);
    } catch (e) {
      bulkNote = `Failed: ${e}`;
    }
    bulkBusy = false;
  }

  const setBike = (id: string | null) =>
    bulk(() => assignBike(picked, id), id ? `set to ${bikeName(id) ?? "the bike"}` : "without a bike now");
  const setType = (t: RideType) =>
    bulk(() => assignSport(picked, sportOfRideType(t)), `set to ${RIDE_TYPES.find((r) => r.value === t)?.label ?? t}`);

  $effect(() => {
    if (selecting && !picker) return closeOnEscape(toggleSelecting);
  });

  onMount(() => {
    refreshGear(true);
    void refreshHistory();
    // A Garmin sync may import or match activities.
    return onGarminSynced(() => void refreshHistory());
  });
</script>

{#snippet actions()}
  <div class="hactions">
    <button class="outline" class:on={selecting} aria-pressed={selecting} disabled={!cyclingIds.length && !selecting} onclick={toggleSelecting}
      title="Select rides to set their bike or ride type">Select</button>
    <button class="import" disabled={importing} onclick={doImport}>{importing ? "Importing…" : "Import FIT"}</button>
  </div>
{/snippet}

{#if bulkNote}<p class="muted bulknote">{bulkNote}</p>{/if}
{#if history.error}<p class="error">{history.error}</p>{/if}
{#if importError}<p class="error">{importError}</p>{/if}
{#if report}
  <div class="report card" role="status">
    <b>{importSummary(report)}</b>
    {#if report.duplicates.length}
      <p class="muted">Already in History: {report.duplicates.join(", ")}</p>
    {/if}
    {#each report.failed as f (f.file)}
      <p class="fail"><span>{f.file}</span> <span class="muted">{f.error}</span></p>
    {/each}
  </div>
{/if}

{#if history.loaded && history.list.length === 0}
  <p class="muted">No activities yet. Finished rides of at least a minute are saved here, or import FIT files from Garmin, Strava, Wahoo or Zwift.</p>
  <div class="filters">{@render actions()}</div>
{:else}
  <div class="filters">
    <Segmented label="Group by" options={[{ value: "week", label: "Weeks" }, { value: "month", label: "Months" }]} value={history.by} onchange={regroup} />
    <Segmented label="Type" options={TYPES} value={history.filter.type} onchange={(v) => (history.filter.type = v)} />
    {#if bikes.length + retiredBikes.length}
      <select aria-label="Bike" bind:value={history.filter.bike}>
        <option value="all">All bikes</option>
        {#each [...bikes, ...retiredBikes] as b (b.id)}<option value={b.id}>{b.name}</option>{/each}
        <option value="none">No bike</option>
      </select>
    {/if}
    {#if years.length > 1}
      <select aria-label="Year" bind:value={history.filter.year}>
        <option value="all">All years</option>
        {#each years as y (y)}<option value={y}>{y}</option>{/each}
      </select>
    {/if}
    {#if filtered}<button class="clear" onclick={clearFilter}>Clear filters</button>{/if}
    {@render actions()}
  </div>
  {#if history.loaded && !list.length}<p class="muted">No activities match these filters.</p>{/if}
  <div class="list">
    {#each groups.slice(0, history.shown) as g, gi (g.key)}
      {@const open = isOpen(g, gi)}
      <button class="group" aria-expanded={open} onclick={() => toggle(g, gi)}>
        <span class="caret" class:open aria-hidden="true"><Icon name="chevron" size={18} /></span>
        <b>{g.label}</b>
        <span class="gsum">{g.items.length} {g.items.length === 1 ? "activity" : "activities"}, {durationText(g.movingS / 60)}, {Math.round(g.load)} TSS</span>
      </button>
      {#if open}
        <div class="items">
          {#each g.items as a (a.id)}
            {@const load = activityLoad(a)}
            {@const cyc = isCycling(a.sport)}
            {@const at = new Date(a.startTime)}
            <button class="item" class:sel={selected.has(a.id)} disabled={selecting && !cyc}
              aria-pressed={selecting ? selected.has(a.id) : undefined} title={dateTime(a.startTime)} onclick={() => onRow(a)}>
              {#if selecting}<span class="check" aria-hidden="true">{#if selected.has(a.id)}<Icon name="check" size={16} />{/if}</span>{/if}
              <span class="date"><b>{at.getDate()}</b>{WEEKDAYS[(at.getDay() + 6) % 7]}</span>
              <span class="name"><b>{a.name}</b><span>{about(a, cyc)}</span></span>
              <span class="time">{durationText(a.movingS / 60)}</span>
              <span class="watts">{#if a.avgPowerW != null}{num(a.avgPowerW)} W{:else}<span class="muted">No power</span>{/if}</span>
              <span class="tss" title={load?.source === "hrTss" ? "From heart rate" : undefined}>{#if load}<b>{Math.round(load.value)}</b> TSS{:else}<span class="muted">No load</span>{/if}</span>
              <span class="rpe" title={rpeLabel(a.rpe)}>{#if a.rpe != null}<b>{a.rpe}</b><span class="ebar" aria-hidden="true"><i style:width={`${a.rpe * 10}%`}></i></span>{:else}<span class="muted">Not rated</span>{/if}</span>
              <span class="go" aria-hidden="true"><Icon name="chevron" size={18} /></span>
            </button>
          {/each}
        </div>
      {/if}
    {/each}
    {#if groups.length > history.shown}
      <button class="more" onclick={() => (history.shown += 12)}>Show older</button>
    {/if}
  </div>
{/if}

{#if selecting}
  <div class="barspace" aria-hidden="true"></div>
  <div class="selbar" role="toolbar" aria-label="Selection">
    <span class="selcount" aria-live="polite"><b>{picked.length}</b> cycling ride{picked.length === 1 ? "" : "s"} selected</span>
    <button disabled={picked.length === cyclingIds.length} onclick={() => (selected = new Set(cyclingIds))}>Select all</button>
    <button disabled={!picked.length} onclick={() => (selected = new Set())}>Clear</button>
    <button class="main" disabled={!picked.length || bulkBusy} onclick={() => (picker = "bike")}>Set bike…</button>
    <button class="main" disabled={!picked.length || bulkBusy} onclick={() => (picker = "type")}>Set type…</button>
    <button onclick={toggleSelecting}>Done</button>
  </div>
{/if}

{#if picker}
  <Dialog title={`${picker === "bike" ? "Bike" : "Ride type"} for ${rides(picked.length)}`} keep="Cancel" onclose={() => (picker = null)}>
    <div class="choices">
      {#if picker === "bike"}
        {#each bikes as b (b.id)}<button onclick={() => setBike(b.id)}>{b.name}</button>{/each}
        {#each retiredBikes as b (b.id)}<button onclick={() => setBike(b.id)}>{b.name} <span class="muted">retired</span></button>{/each}
        {#if !bikes.length && !retiredBikes.length}<p>No bikes yet: add them in Gear.</p>{/if}
        <button onclick={() => setBike(null)}>No bike</button>
      {:else}
        {#each RIDE_TYPES as t (t.value)}
          <button class:cur={picked.length > 0 && picked.every((id) => rideTypeOfSport(history.list.find((a) => a.id === id)?.sport ?? "other") === t.value)} onclick={() => setType(t.value)}>{t.label}</button>
        {/each}
      {/if}
    </div>
  </Dialog>
{/if}

<style>
  .report { margin-bottom: 12px; display: flex; flex-direction: column; gap: 0.3rem; }
  .report p { margin: 0; font-size: 0.88rem; word-break: break-word; }
  .fail span:first-child { color: var(--bad); }
  .bulknote { margin: 0 0 8px; }
  .filters { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 14px; }
  .filters select { max-width: 12rem; min-height: 48px; border-radius: 24px; padding-inline: 18px; font-weight: 500; }
  .clear { background: transparent; color: var(--primary); }
  .hactions { display: flex; gap: 10px; margin-left: auto; }
  .hactions button { min-height: 48px; padding-inline: 20px; font-weight: 600; }
  .outline { background: transparent; border-color: var(--outline); }
  .outline.on { background: var(--primary-container); color: var(--on-primary-container); border-color: var(--primary); }
  .import { background: var(--secondary-container); color: var(--on-secondary-container); }

  .list { display: flex; flex-direction: column; margin-top: 8px; }
  .group { display: flex; align-items: center; gap: 10px; min-height: 48px; padding: 4px 18px 4px 6px; background: transparent; text-align: left; }
  .group b { font-weight: 600; }
  .gsum { margin-left: auto; color: var(--muted); font-size: 0.92rem; font-variant-numeric: tabular-nums; }
  .caret { display: flex; transition: transform 0.15s; }
  .caret.open { transform: rotate(90deg); }
  @media (prefers-reduced-motion: reduce) { .caret { transition: none; } }
  .items { display: flex; flex-direction: column; gap: 3px; border-radius: 24px; overflow: hidden; }
  .item {
    display: flex; align-items: center; gap: 18px; width: 100%; min-height: 62px; padding: 8px 18px; border-radius: 6px;
    background: var(--low); font-weight: 400; text-align: left; font-variant-numeric: tabular-nums;
  }
  .item:focus-visible { outline-offset: -3px; }
  .date { flex: 0 0 38px; display: flex; flex-direction: column; align-items: center; color: var(--muted); font-size: 0.8rem; line-height: 1.25; }
  .date b { color: var(--text); font-size: 1.25rem; font-weight: 700; }
  .name { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name b { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .name span { color: var(--muted); font-size: 0.88rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .time { flex: 0 0 80px; font-weight: 600; }
  .watts { flex: 0 0 84px; }
  .tss { flex: 0 0 84px; color: var(--muted); }
  .tss b { color: var(--text); font-size: 1.12rem; }
  .rpe { flex: 0 0 96px; display: flex; align-items: center; gap: 8px; }
  .rpe b { min-width: 1.2em; }
  .ebar { flex: 1; height: 7px; border-radius: 4px; background: var(--highest); overflow: hidden; }
  .ebar i { display: block; height: 100%; border-radius: 4px; background: var(--primary); }
  .go { display: flex; color: var(--muted); }
  .check { flex: none; display: grid; place-items: center; width: 24px; height: 24px; border-radius: 8px; border: 2px solid var(--outline); color: var(--on-primary); }
  .item.sel { background: var(--primary-container); color: var(--on-primary-container); }
  .item.sel .check { background: var(--primary); border-color: var(--primary); }
  .more { min-height: 52px; margin-top: 8px; background: transparent; color: var(--primary); font-weight: 600; }
  .barspace { height: 5.5rem; }
  .selbar {
    position: fixed; z-index: 5; left: calc(50% + var(--nav-w) / 2); bottom: calc(var(--nav-h) + 0.75rem); transform: translateX(-50%);
    width: min(calc(100% - var(--nav-w) - 1.5rem), 1160px); box-sizing: border-box; display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap;
    padding: 0.6rem 0.75rem; border-radius: 34px; background: var(--highest); box-shadow: 0 6px 24px rgb(0 0 0 / 0.4);
  }
  .selbar button { min-height: 48px; }
  .selbar .main { background: var(--secondary-container); color: var(--on-secondary-container); font-weight: 600; }
  .selcount { margin-right: auto; padding: 0 0.6rem; font-variant-numeric: tabular-nums; }
  .selcount b { font-size: 1.1rem; }
  .choices { display: flex; flex-direction: column; gap: 4px; }
  .choices button { min-height: 52px; border-radius: 14px; background: var(--highest); text-align: left; }
  .choices .cur { background: var(--primary-container); color: var(--on-primary-container); }
  @media (max-width: 960px) { .watts, .go { display: none; } .rpe { flex-basis: 70px; } }
  @media (max-width: 640px) { .rpe, .time { display: none; } .item { gap: 12px; } .gsum { font-size: 0.8rem; } }
</style>
