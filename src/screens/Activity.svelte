<script lang="ts">
  // One saved activity: its load against the plan and the effort, its figures, the chart over the
  // planned workout (its steps on demand, D-55), then the analysis (D-33) and the bike. Export and
  // delete are in the heading's menu. On the focused chart, left/right move its cursor.
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { activityAnalysis, activityLoad, type ActivityAnalysis } from "../lib/analytics";
  import { ZONES, wattRange } from "../lib/chart";
  import { dateTime, minutes, num } from "../lib/format";
  import { HR_ZONE_NAMES } from "../lib/hrZones";
  import { hasValues, pickBests } from "../lib/dashboardView";
  import ActivityChart from "../lib/ActivityChart.svelte";
  import BestEfforts from "../lib/BestEfforts.svelte";
  import ZoneBars from "../lib/ZoneBars.svelte";
  import Dialog from "../lib/Dialog.svelte";
  import Icon from "../lib/Icon.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import Tiles, { type Tile } from "../lib/Tiles.svelte";
  import { durationText, loadBar } from "../lib/calendarView";
  import { distance, distanceUnit } from "../lib/settings";
  import { settings } from "../lib/stores/settings.svelte";
  import RpePicker from "../lib/RpePicker.svelte";
  import { back, reset } from "../lib/stores/router.svelte";
  import { history, rate, removeActivity, exportFit, fitPath, assignBike, assignSport, openActivityId, refreshHistory, replaceActivity } from "../lib/stores/activities.svelte";
  import { garminBadge } from "../lib/garmin";
  import { onGarminSynced } from "../lib/stores/garmin.svelte";
  import { get as getActivity, workoutFit, type ActivityWorkout, type PlannedFit } from "../lib/activities";
  import EffortList from "../lib/EffortList.svelte";
  import StepTable from "../lib/StepTable.svelte";
  import RideCompare from "../lib/RideCompare.svelte";
  import RidePicker from "../lib/RidePicker.svelte";
  import RideVerdict from "../lib/RideVerdict.svelte";
  import { rideCompare, rideInsight, type Comparison, type RideInsight } from "../lib/rideInsight";
  import { fitSummary, plannedNote, stepRows, targetPieces } from "../lib/workoutFit";
  import { gear, refreshGear } from "../lib/stores/gear.svelte";
  import { RIDE_TYPES, isCycling, rideTypeOfSport, sportOfRideType, type RideType } from "../lib/wear";

  const a = $derived(history.current);
  let confirming = $state(false);
  let message = $state<string | null>(null);
  let busy = $state(false);

  let detail = $state<ActivityAnalysis | null>(null);
  let detailError = $state<string | null>(null);
  let detailLoading = $state(false);
  const an = $derived(detail?.analysis ?? a?.analysis ?? null);
  const bests = $derived(pickBests(an?.powerBests));
  const hasSeries = $derived(!!detail && (hasValues(detail.power) || hasValues(detail.hr)));

  // The planned workout lined up with the ride (D-55). The note shows only for a ride that
  // stands for a session (Rust's pairing: not a session that refused it) and could not line up.
  let planned = $state<ActivityWorkout | null>(null);
  let plannedSession = $state<string | null>(null);
  const targets = $derived(planned ? targetPieces(planned.fit, planned.segments) : []);
  const rows = $derived(planned ? stepRows(planned.fit, planned.segments) : []);

  let plannedLoaded = $state(false);

  async function loadPlanned(id: string) {
    planned = null;
    plannedSession = null;
    plannedLoaded = false;
    let result: PlannedFit | null = null;
    try {
      result = await workoutFit(id);
    } catch {
      /* no overlay */
    }
    // A newer activity may have taken over while this call was running.
    if (history.current?.id !== id) return;
    planned = result?.workout ?? null;
    plannedSession = result?.sessionId ?? null;
    plannedLoaded = true;
  }

  // What the ride taught. Asked again once it is rated: the effort is part of it.
  let insight = $state<RideInsight | null>(null);
  async function loadInsight(id: string) {
    const i = await rideInsight(id).catch(() => null);
    if (history.current?.id === id) insight = i;
  }

  // The ride it is compared with: the one Rust finds, or the one picked.
  let picked = $state<Comparison | null>(null);
  let picking = $state(false);
  const comparison = $derived(picked ?? insight?.comparison ?? null);
  const comparable = $derived(!!a && isCycling(a.sport) && a.avgPowerW != null);

  function openPicker() {
    picking = true;
    if (!history.loaded) void refreshHistory();
  }
  async function compareWith(other: string) {
    picking = false;
    const id = a?.id;
    if (!id) return;
    try {
      const c = await rideCompare(id, other);
      if (history.current?.id === id) picked = c;
    } catch (e) {
      message = String(e);
    }
  }
  const openOther = (id: string) => openActivityId(id).catch((e) => (message = String(e)));

  async function rated(v: number) {
    if (!a) return;
    const { id } = a;
    await rate(id, v);
    void loadInsight(id);
    if (picked) void compareWith(picked.then.id);
  }

  async function loadDetail(id: string) {
    void loadPlanned(id);
    void loadInsight(id);
    detailLoading = true;
    try {
      detail = await activityAnalysis(id);
      detailError = null;
    } catch (e) {
      detailError = String(e);
    }
    detailLoading = false;
  }

  // Bike and ride type (D-38), cycling rides only.
  const cycling = $derived(!!a && isCycling(a.sport));
  const bikeChoices = $derived.by(() => {
    const all = gear.overview?.bikes ?? [];
    // Retired bikes only when this ride is on one.
    return all.filter((b) => b.retiredAt == null || b.id === a?.bikeId);
  });
  let gearBusy = $state(false);

  async function changeGear(f: () => Promise<number>) {
    if (gearBusy) return;
    gearBusy = true;
    message = null;
    try {
      await f();
      refreshGear(true);
    } catch (e) {
      message = String(e);
    }
    gearBusy = false;
  }

  const pickBike = (v: string) => a && changeGear(() => assignBike([a.id], v || null));
  const pickType = (t: RideType) => a && rideTypeOfSport(a.sport) !== t && changeGear(() => assignSport([a.id], sportOfRideType(t)));

  function goBack() {
    if (!back()) reset("calendar");
  }

  async function doExport() {
    if (!a || busy) return;
    busy = true;
    message = null;
    try {
      const where = await exportFit(a.id);
      message = where ? `FIT saved: ${where}` : null;
    } catch (e) {
      // No dialog available (or it failed): show where the file is.
      let path = "";
      try {
        path = await fitPath(a.id);
      } catch {
        /* no file */
      }
      message = `Export failed (${e}).${path ? ` The FIT file is at ${path}` : ""}`;
    }
    busy = false;
  }

  const badge = $derived(a ? garminBadge(a) : null);
  const about = $derived(a ? [dateTime(a.startTime), a.ftpW ? `FTP ${a.ftpW} W` : null, badge === "garmin" ? "from Garmin" : badge ? "also on Garmin" : null].filter(Boolean).join(", ") : "");

  const load = $derived(a && activityLoad(a));
  const plannedTss = $derived(planned?.plannedTss ?? a?.plannedTss ?? null);
  const bar = $derived(load && plannedTss ? loadBar(load.value, plannedTss) : null);
  let showSteps = $state(false);
  const tiles = $derived.by((): Tile[] => {
    if (!a) return [];
    const u = settings.prefs.units;
    const max = (v: number | null) => (v ? `max ${num(v)}` : null);
    return [
      { label: "Time", value: durationText(a.movingS / 60), sub: a.durationS - a.movingS >= 60 ? `${durationText(a.durationS / 60)} with pauses` : null },
      ...(a.distanceM != null ? [{ label: "Distance", value: distance(a.distanceM, u), unit: distanceUnit(u) }] : []),
      { label: "Average", value: num(a.avgPowerW), unit: "W", sub: max(a.maxPowerW) },
      { label: "Normalized", value: num(a.npW), unit: "W", sub: a.if != null ? `intensity ${num(a.if, 2)}` : null },
      { label: "Heart rate", value: num(a.avgHrBpm), unit: "bpm", sub: max(a.maxHrBpm) },
      { label: "Cadence", value: num(a.avgCadenceRpm), unit: "rpm" },
      { label: "Energy", value: num(a.kj), unit: "kJ" },
      ...(detail?.weightKg ? [{ label: "Weight", value: num(detail.weightKg, 1), unit: "kg", sub: a.npW ? `${num(a.npW / detail.weightKg, 1)} W/kg normalized` : null }] : []),
    ];
  });


  async function doDelete() {
    if (!a) return;
    const id = a.id;
    confirming = false;
    try {
      await removeActivity(id);
      goBack();
    } catch (e) {
      message = `Delete failed: ${e}`;
    }
  }

  onMount(() => {
    if (a) loadDetail(a.id);
    refreshGear(true);
    // A Garmin sync may match this activity (garminId, RPE, heart rate).
    const offSynced = onGarminSynced(() => {
      const id = history.current?.id;
      if (!id) return;
      const { avgHrBpm: hr, rpe } = history.current!;
      getActivity(id).then((now) => {
        replaceActivity(now);
        // The watch's heart rate came in: the chart and the zones need it too.
        if (now.avgHrBpm !== hr && history.current?.id === id) void loadDetail(id);
        else if (now.rpe !== rpe) void loadInsight(id);
      }).catch(() => {});
    });
    // Re-analysis after an FTP or HR profile change (D-50): reload this activity and its analysis.
    const offChanged = listen("analytics:changed", () => {
      const id = history.current?.id;
      if (!id) return;
      getActivity(id).then(replaceActivity).catch(() => {});
      void loadDetail(id);
    });
    return () => {
      offSynced();
      void offChanged.then((f) => f()).catch(() => {});
    };
  });
</script>

{#snippet figures(items: [string, number | null | undefined][], unit: string)}
  <dl class="figures">{#each items as [label, v] (label)}<div><dt>{label}</dt><dd><b>{num(v)}</b> {unit}</dd></div>{/each}</dl>
{/snippet}

{#if a}
  <PageHead title={a.name} sub={about} back="Back" onback={goBack}>
    {#snippet actions()}
      <MenuButton label="More for this ride" items={[{ label: "Export FIT", onclick: doExport, disabled: busy }, { label: "Delete ride", onclick: () => (confirming = true), danger: true }]} />
    {/snippet}
  </PageHead>
  {#if message}<p class="msg muted">{message}</p>{/if}

  <div class="page">
    {#if insight?.verdict}<section class="card" aria-label="In short"><RideVerdict verdict={insight.verdict} /></section>{/if}
    <div class="pair">
      <section class="load" aria-label="Load">
        <p class="hero"><b>{load ? Math.round(load.value) : "—"}</b>
          <span>{plannedTss && load ? `of ${Math.round(plannedTss)} TSS planned` : `TSS${load?.source === "hrTss" ? " from heart rate" : ""}`}</span>
          {#if bar}<strong class:warn={bar.tooMuch}>{bar.diff}</strong>{/if}</p>
        {#if bar}
          <span class="lbar" class:over={bar.extra > 0} aria-hidden="true"><i style:width="{bar.done}%"></i>{#if bar.extra > 0}<i class="extra" class:warn={bar.tooMuch}></i>{/if}</span>
        {:else if !load}<p>Load needs power and your FTP, or heart rate and your maximum.</p>{/if}
      </section>
      <div class="card effort"><RpePicker compact value={a.rpe} onpick={rated} /></div>
    </div>

    <Tiles label="Figures" items={tiles} />

    <section class="card" aria-label="Ride chart">
      <div class="chead">
        <h2>{planned ? "Planned and ridden" : "Ride chart"}</h2>
        {#if planned}
          <button class="steps" aria-expanded={showSteps} onclick={() => (showSteps = !showSteps)}>
            {fitSummary(planned.fit) ?? "Planned steps"}<span class="caret" class:open={showSteps} aria-hidden="true"><Icon name="chevron" size={16} /></span>
          </button>
          <span class="muted plan">{planned.title}, {minutes(planned.plannedDurationS)} planned</span>
        {/if}
      </div>
      {#if planned && showSteps}<div class="table"><StepTable {rows} /></div>{/if}
      {#if detailLoading && !detail}
        <p class="muted">Loading…</p>
      {:else if detailError}
        <p class="muted">The chart is not available ({detailError}).</p>
      {:else if detail && hasSeries}
        <ActivityChart data={detail} ftpW={a.ftpW} {targets} outdoor={a.sport !== "indoorCycling"} />
      {:else if detail}
        <p class="muted">No recorded samples for this activity (no FIT file on this device).</p>
      {/if}
      {#if !an && !detailLoading}<p class="hint muted">No analysis yet for this activity.</p>{/if}
      {#if !planned && plannedNote(plannedSession, plannedLoaded, planned, hasSeries)}
        <p class="hint muted">The planned workout couldn't be lined up with this ride.</p>
      {/if}
    </section>

    {#if insight?.efforts}
      <section class="card" aria-label="Efforts"><EffortList efforts={insight.efforts} ftpW={a.ftpW} /></section>
    {/if}

    {#if comparison}
      <section class="card" aria-label="Against another ride"><RideCompare {comparison} onopen={openOther} onpick={openPicker} /></section>
    {:else if comparable && insight}
      <button class="compare" onclick={openPicker}>Compare with another ride</button>
    {/if}

    <div class="cards">
      {#if an?.zoneS}
        <section class="card">
          <h2>Power</h2>
          {@render figures([["Average", a.avgPowerW], ["Max", a.maxPowerW], ["Normalized", a.npW]], "W")}
          <h3>Time in power zones</h3>
          <ZoneBars label="Time in power zones"
            rows={ZONES.map((z, i) => ({ name: z.name, label: z.label, range: wattRange(i, a.ftpW), seconds: an.zoneS?.[i] ?? 0, color: z.color }))} />
        </section>
      {/if}
      {#if an?.hrZoneS}
        <section class="card">
          <h2>Heart rate</h2>
          {@render figures([["Average", a.avgHrBpm], ["Max", a.maxHrBpm]], "bpm")}
          <h3>Time in heart rate zones</h3>
          <ZoneBars label="Time in heart rate zones"
            rows={HR_ZONE_NAMES.map((label, i) => ({ name: `Z${i + 1}`, label, seconds: an.hrZoneS?.[i] ?? 0, color: ZONES[i].color }))} />
        </section>
      {/if}
    </div>

    {#if bests.length}
      <section class="card">
        <h2>Best efforts</h2>
        <BestEfforts {bests} ftpW={a.ftpW} weightKg={detail?.weightKg} />
      </section>
    {/if}

    {#if cycling}
      <section class="card">
        <h2>Bike and ride type</h2>
        <div class="gear">
          <select aria-label="Bike" value={a.bikeId ?? ""} disabled={gearBusy} onchange={(e) => pickBike(e.currentTarget.value)}>
            <option value="">No bike</option>
            {#if a.bikeId && !bikeChoices.some((b) => b.id === a.bikeId)}<option value={a.bikeId}>Unknown bike</option>{/if}
            {#each bikeChoices as b (b.id)}<option value={b.id}>{b.name}{b.retiredAt != null ? " (retired)" : ""}</option>{/each}
          </select>
          <select aria-label="Ride type" value={rideTypeOfSport(a.sport) ?? "indoor"} disabled={gearBusy} onchange={(e) => pickType(e.currentTarget.value as RideType)}>
            {#each RIDE_TYPES as t (t.value)}<option value={t.value}>{t.label}</option>{/each}
          </select>
        </div>
      </section>
    {/if}
  </div>

  {#if picking}<RidePicker ride={a} rides={history.list} onpick={compareWith} onclose={() => (picking = false)} />{/if}
  {#if confirming}
    <Dialog title="Delete this ride?" keep="Keep it" confirm="Delete" danger onclose={() => (confirming = false)} onconfirm={doDelete}>
      <p>{a.name}, {dateTime(a.startTime)}. It leaves your history and your training load. You can't undo this.</p>
    </Dialog>
  {/if}
{:else}
  <p class="muted">This ride is not available.</p>
  <button onclick={goBack}>Back</button>
{/if}

<style>
  p { margin: 0; }
  .msg { margin-bottom: 12px; word-break: break-word; }
  .page { display: flex; flex-direction: column; gap: 12px; }
  .pair { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 4fr); gap: 12px; }
  .load { display: flex; flex-direction: column; justify-content: center; gap: 14px; padding: 18px 26px 22px; border-radius: 28px; background: var(--primary-container); color: var(--on-primary-container); }
  .hero { display: flex; align-items: baseline; flex-wrap: wrap; gap: 4px 14px; font-variant-numeric: tabular-nums; }
  .hero b { font-size: 4rem; line-height: 1; font-weight: 800; letter-spacing: -0.03em; }
  .hero span { font-weight: 500; }
  .hero strong { margin-left: auto; font-size: 1.3rem; }
  .hero .warn { color: var(--warn); }
  .lbar { display: flex; gap: 3px; height: 10px; border-radius: 5px; background: color-mix(in srgb, currentColor 20%, transparent); overflow: hidden; }
  .lbar.over { background: transparent; }
  .lbar i { flex: none; border-radius: 5px; background: var(--primary); }
  .lbar.over i:first-child { flex-shrink: 1; }
  .lbar .extra { flex: 1 0 5px; background: currentColor; }
  .lbar .extra.warn { background: var(--warn); }
  .effort { padding: 16px 24px; }
  h2 { margin: 0 0 12px; font-size: 1.06rem; }
  .chead { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 12px; margin-bottom: 8px; }
  .chead h2 { margin: 0; }
  .steps { display: inline-flex; align-items: center; gap: 6px; min-height: 44px; padding: 0 16px; background: var(--high); }
  .caret { display: flex; transform: rotate(90deg); }
  .caret.open { transform: rotate(-90deg); }
  .plan { margin-left: auto; font-size: 0.9rem; }
  .table { margin-bottom: 18px; }
  .hint { margin-top: 8px; font-size: 0.88rem; }
  .compare { min-height: 48px; }
  .cards:empty { display: none; }
  .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(330px, 1fr)); gap: 12px; }
  h3 { margin: 0 0 12px; color: var(--muted); font-size: 0.92rem; font-weight: 600; }
  .figures { display: flex; flex-wrap: wrap; gap: 8px 32px; margin: 0 0 18px; font-variant-numeric: tabular-nums; }
  dt { color: var(--muted); font-size: 0.9rem; }
  dd { margin: 0; color: var(--muted); }
  dd b { font-size: 1.45rem; color: var(--text); }
  .gear { display: flex; flex-wrap: wrap; gap: 8px; }
  .gear select { min-height: 48px; border-radius: 24px; padding-inline: 18px; font-weight: 500; }
  @media (max-width: 860px) { .pair { grid-template-columns: minmax(0, 1fr); } .plan { margin-left: 0; } .cards { grid-template-columns: minmax(0, 1fr); } }
</style>
