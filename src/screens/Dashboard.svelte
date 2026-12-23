<script module lang="ts">
  import type { Dashboard as Data } from "../lib/analytics";
  /** What Progress showed last, shown again at once while it refreshes. */
  let last: Data | null = null;
</script>

<script lang="ts">
  // Progress (D-33), in three views. Load: form on its gauge, fitness chart, weekly load, intensity,
  // goals and the load metrics; Totals (D-58); Power curve. All numbers come from Rust
  // (`analytics_dashboard`); this page only lays them out.
  // On a focused chart, left/right move its cursor.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { onGarminSynced } from "../lib/stores/garmin.svelte";
  import { dashboard, type Dashboard, type Metric } from "../lib/analytics";
  import {
    KEY_BESTS, POLAR_MODELS, RANGES, SEILER, TODAY, clampWindow, dateOfMs, durationLabel, sliceWindow, type FitWindow,
    goalView, pctLabel, shares, signed, vsRange,
  } from "../lib/dashboardView";
  import { go } from "../lib/stores/router.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import FitnessChart from "../lib/FitnessChart.svelte";
  import WeeklyLoadChart from "../lib/WeeklyLoadChart.svelte";
  import PowerCurveChart from "../lib/PowerCurveChart.svelte";
  import InsightRow from "../lib/InsightRow.svelte";
  import Icon from "../lib/Icon.svelte";
  import InsightBody from "../lib/InsightBody.svelte";
  import { GAUGE, gaugePct, gaugePos } from "../lib/insights";
  import { FORM_TEXT } from "../lib/todayView";
  import Tiles from "../lib/Tiles.svelte";
  import Stats from "./Stats.svelte";

  let view = $state<"load" | "stats" | "curve">("load");
  /** The fitness chart's days: the range picked, ending today unless the rider went back (D-59). */
  let fitView = $state<FitWindow>({ end: TODAY, length: 42 });
  let dash = $state.raw<Dashboard | null>(last);
  let loading = $state(false);
  let error = $state<string | null>(null);
  /** The load metric whose explainer is open. */
  let openMetric = $state<Metric | null>(null);

  const units = $derived(settings.prefs.units);
  const form = $derived(dash?.form ?? null);
  const empty = $derived(!!dash && !dash.form && dash.fitness.every((f) => f.load === 0));
  const tssGoal = $derived(dash?.goals.find((g) => g.kind === "tss")?.target ?? null);
  const goals = $derived((dash?.goals ?? []).map((g) => goalView(g, units)));
  const pol = $derived(dash?.polarization ?? null);
  /** Best ever at the key durations, per kilo when the weight is known. */
  const bestTiles = $derived((dash?.curve ?? []).filter((p) => KEY_BESTS.includes(p.durationS)).map((p) => ({
    label: durationLabel(p.durationS), value: String(Math.round(p.watts)), unit: "W",
    sub: `${settings.weightKg ? `${(p.watts / settings.weightKg).toFixed(1)} W/kg, ` : ""}${dateOfMs(p.startTime)}`,
  })));
  const polTotal = $derived(pol ? pol.seconds.reduce((a, b) => a + b, 0) : 0);
  const hrShare = $derived(pol && polTotal ? (pol.hrBasedS / polTotal) * 100 : 0);

  /** Activities without load among the days of the fitness chart. */
  const missing = $derived.by(() => {
    const shown = sliceWindow(dash?.fitness ?? [], fitView);
    if (!shown.length) return 0;
    const [from, to] = [shown[0].date, shown[shown.length - 1].date];
    return (dash?.missingDays ?? []).filter((d) => d >= from && d <= to).length;
  });

  function setView(w: FitWindow) {
    const total = dash?.fitness.length ?? 0;
    fitView = { end: w.end >= total - 1 ? TODAY : w.end, length: fitView.length };
  }

  const formInsight = $derived(dash?.insights.find((i) => i.metric === "form") ?? null);
  const formPos = $derived(formInsight && gaugePos(formInsight));
  const FORM_BAND_W = GAUGE.form.bands.map((b, i, all) => gaugePct("form", b.to) - (i ? gaugePct("form", all[i - 1].to) : 0));
  const polPct = $derived(pol ? shares(pol.seconds) : []);

  /** Longer than any history: the series starts at the first activity. */
  const ALL_DAYS = 100_000;

  async function load() {
    loading = true;
    try {
      const fresh = await dashboard(ALL_DAYS);
      if (dash && fitView.end !== TODAY) {
        // an import can add years before: stay on the same day
        const day = dash.fitness[clampWindow(fitView, dash.fitness.length).end]?.date;
        const end = fresh.fitness.findIndex((f) => f.date === day);
        fitView = { ...fitView, end: end < 0 ? TODAY : end };
      }
      last = dash = fresh;
      error = null;
    } catch (e) {
      error = String(e);
    }
    loading = false;
  }

  /** Another range keeps the window's last day. */
  const setRange = (length: number) => (fitView = { ...fitView, length });

  onMount(() => {
    // A Garmin sync may import activities or change the weight.
    const offSynced = onGarminSynced(() => void load());
    void load();
    // Re-analysis after an FTP or HR profile change (D-50).
    const offChanged = listen("analytics:changed", () => void load());
    return () => {
      offSynced();
      void offChanged.then((f) => f());
    };
  });
</script>

{#snippet rows(metrics: Metric[])}
  {#each dash?.insights.filter((i) => metrics.includes(i.metric)) ?? [] as i (i.metric)}
    <InsightRow insight={i} open={openMetric === i.metric} ontoggle={() => (openMetric = openMetric === i.metric ? null : i.metric)} />
  {/each}
{/snippet}

<div class="head">
  <h1>Progress</h1>
  {#if loading}<span class="muted" role="status">Updating…</span>{/if}
  <div class="view">
    <Segmented label="View" value={view} onchange={(v) => (view = v)}
      options={[{ value: "load", label: "Load" }, { value: "stats", label: "Totals" }, { value: "curve", label: "Power curve" }]} />
  </div>
</div>
{#if error}<p class="error">{error}</p>{/if}

{#if view === "stats"}
  <Stats />
{:else if dash && view === "curve"}
  {#if dash.curve.length}
    <div class="curve" class:stale={loading}>
      <div class="cphead">
        {#if dash.cp}
          <p class="hero"><b>{Math.round(dash.cp.cpW)} W</b><span>critical power</span></p>
          <p class="wprime"><span>W′, the work above it</span><b>{(dash.cp.wPrimeJ / 1000).toFixed(1)} kJ</b></p>
          <p class="muted from">From your best efforts of 3 to 20 min in the last 90 days</p>
        {:else}<p class="muted">Critical power needs efforts of 3 to 20 min in the last 90 days.</p>{/if}
      </div>
      <section class="card" aria-label="Best power by duration">
        <h2>Best power by duration</h2>
        <PowerCurveChart curve={dash.curve} curve90={dash.curve90} cp={dash.cp} />
      </section>
      <Tiles label="Best ever" items={bestTiles} />
    </div>
  {:else}
    <section class="card"><p class="muted">No power data yet. Your best efforts appear here after a ride with power.</p></section>
  {/if}
{:else if dash}
  <div class:stale={loading}>
    {#if empty}
      <section class="card empty">
        <h2>No activities yet</h2>
        <p>Fitness, fatigue and form are built from your rides. Ride a workout, or import past activities from Calendar, History, Import FIT (Garmin, Strava, Wahoo, Zwift files).</p>
        <button class="primary" onclick={() => go("calendar", false, "history")}>Go to History</button>
      </section>
    {:else if form}
      <section class="form" aria-label="Form today">
        <p class="hero"><b>{signed(form.formPct)} %</b><span>form today</span></p>
        <button class="gaugebox" aria-expanded={openMetric === "form"} aria-controls="form-more" onclick={() => (openMetric = openMetric === "form" ? null : "form")}>
          <span class="says">{FORM_TEXT[form.band]}<Icon name="info" size={18} /></span>
          <span class="gauge" aria-hidden="true">
            {#each FORM_BAND_W as w, i (i)}<i class="b{i}" style:width="{w}%"></i>{/each}
            {#if formPos != null}<span class="marker" style:left="{formPos}%"></span>{/if}
          </span>
          <span class="ends" aria-hidden="true"><span>Too tired</span><span>Fresh</span></span>
        </button>
        <dl>
          <div><dt><i class="ctl"></i>Fitness</dt><dd>{Math.round(form.ctl)}</dd></div>
          <div><dt><i class="atl"></i>Fatigue</dt><dd>{Math.round(form.atl)}</dd></div>
        </dl>
        {#if formInsight}<div id="form-more" class="card more" hidden={openMetric !== "form"}><InsightBody insight={formInsight} gauge={false} /></div>{/if}
      </section>
    {/if}

    <div class="grid">
      {#if !empty}
        <section class="card" aria-label="Fitness chart">
          <div class="card-head">
            <h2>Fitness, fatigue and form</h2>
            <Segmented label="Chart range" options={RANGES} value={fitView.length} onchange={setRange} />
          </div>
          <FitnessChart fitness={dash.fitness} projection={dash.projection} view={fitView} onview={setView} />
        </section>
        <section class="card" aria-label="Weekly load">
          <h2>Weekly load</h2>
          <WeeklyLoadChart weeks={dash.weeks} {units} {tssGoal} planned={dash.plannedWeeks} />
        </section>
      {/if}
      {#if !empty && pol}
        <section class="card" aria-label="Intensity distribution">
          <h2>Where the time went, 28 days</h2>
          {#if polTotal > 0}
            <div class="split" role="img" aria-label={SEILER.map((z, i) => `${z.name} ${pctLabel(polPct[i])}`).join(", ")}>
              {#each SEILER as z, i (z.name)}{#if polPct[i] > 0}<i style:flex-grow={polPct[i]} style:background={z.color}></i>{/if}{/each}
            </div>
            <ul class="zones">
              {#each SEILER as z, i (z.name)}
                {@const at = vsRange(pol.pct[i], z.target)}
                <li><i style:background={z.color}></i><span class="name">{z.name} <span class="muted">{z.detail.replace("–", " and ")}</span></span><b>{pctLabel(polPct[i])}</b><span class="target" class:off={at !== "in"}>{at === "in" ? "" : `${at} `}target {z.target[0]} to {z.target[1]} %</span></li>
              {/each}
            </ul>
            <p class="muted">
              {POLAR_MODELS[pol.model]}{pol.index != null ? `, index ${pol.index.toFixed(2)} (polarized above 2)` : ""}.
              {pol.hrBasedS > 0 ? `${pctLabel(hrShare)} of this time comes from heart rate.` : ""}
            </p>
          {:else}
            <p class="muted">No time in zones in the last 28 days. It needs power with an FTP, or heart rate with a maximum.</p>
          {/if}
        </section>
      {/if}
      <section class="card" aria-label="Goals">
        <div class="card-head"><h2>Goals, last 7 days</h2><button class="link" onclick={() => go("settings", false, "goals")}>Edit</button></div>
        {#each goals as g (g.kind)}
          <div class="goal">
            <div><span>{g.label}</span><span><b>{g.done}</b> <span class="muted">of {g.target}</span></span></div>
            <div class="track" role="progressbar" aria-label={g.label} aria-valuenow={Math.round(g.pct)} aria-valuemin="0" aria-valuemax="100"><i style:width={`${g.pct}%`}></i></div>
          </div>
        {:else}
          <p class="muted">No goals set.</p>
        {/each}
      </section>
      {#if !empty}
        <section class="card wide" aria-label="Load details">
          <h2>How you load, 7 days</h2>
          <div class="rows">
            {#each dash.insights.filter((i) => i.metric !== "form") as i (i.metric)}
              <InsightRow insight={i} open={openMetric === i.metric} ontoggle={() => (openMetric = openMetric === i.metric ? null : i.metric)} />
            {/each}
          </div>
          <p class="muted">
            {dash.rest.last28} rest days in 28 days{dash.rest.daysSinceLast == null ? "" : dash.rest.daysSinceLast === 0 ? ", the last one today" : `, the last one ${dash.rest.daysSinceLast} day${dash.rest.daysSinceLast > 1 ? "s" : ""} ago`}.
          </p>
          {#if missing > 0}
            <p class="muted">{missing} {missing === 1 ? "activity has" : "activities have"} no load. Without power, load needs heart rate and your maximum or threshold heart rate.</p>
            <button class="link" onclick={() => go("settings")}>Set heart rate in Settings</button>
          {/if}
        </section>
      {/if}
    </div>
  </div>
{:else if !error}
  <p class="muted">Loading…</p>
{/if}

<style>
  .head { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; margin-bottom: 20px; }
  h1 { margin: 0; font-size: 2.2rem; }
  .view { margin-left: auto; }
  .stale { opacity: 0.6; transition: opacity 0.15s; }
  h2 { margin: 0; font-size: 1.12rem; font-weight: 600; }
  p { margin: 0; }
  .empty { display: flex; flex-direction: column; align-items: flex-start; gap: 12px; margin-bottom: 12px; }
  .empty p { max-width: 40rem; }

  .form { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 16px 40px; margin-bottom: 24px; }
  .hero { display: flex; align-items: baseline; gap: 12px; }
  .hero b { font-size: 4.75rem; line-height: 1; font-weight: 800; letter-spacing: -0.03em; white-space: nowrap; }
  .hero span { color: var(--muted); font-size: 1.06rem; font-weight: 600; }
  .gaugebox { flex: 1 1 280px; max-width: 440px; display: block; padding: 0; background: transparent; border-radius: 12px; text-align: left; font-weight: 400; }
  .says { display: flex; align-items: center; gap: 8px; font-weight: 600; }
  .says :global(svg) { color: var(--muted); }
  .gauge { position: relative; display: flex; gap: 3px; height: 12px; margin: 14px 0 10px; }
  .gauge i { box-sizing: border-box; border-radius: 3px; background: var(--highest); }
  .gauge .b0 { border-radius: 6px 3px 3px 6px; background: color-mix(in srgb, var(--bad) 45%, var(--bg)); }
  .gauge .b1 { background: var(--primary); }
  .gauge .b2 { border-radius: 3px 6px 6px 3px; }
  .marker { position: absolute; top: -6px; width: 6px; height: 24px; margin-left: -3px; border-radius: 3px; background: var(--now); box-shadow: 0 0 0 3px var(--bg); }
  .ends { display: flex; justify-content: space-between; color: var(--muted); font-size: 0.88rem; }
  .form dl { display: flex; gap: 36px; margin: 0 0 0 auto; }
  dt { display: flex; align-items: center; gap: 8px; color: var(--muted); }
  dt i { width: 16px; height: 5px; border-radius: 3px; }
  .ctl { background: var(--primary); }
  .atl { background: var(--series-2); }
  dd { margin: 0; font-size: 2.1rem; line-height: 1.2; font-weight: 700; }
  .more { flex: 1 0 100%; box-sizing: border-box; }

  .grid { display: grid; grid-template-columns: minmax(0, 1.9fr) minmax(0, 1fr); gap: 12px; }
  .grid .card, .more { border-radius: 28px; padding: 22px 24px; }
  .grid .card { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
  .wide { grid-column: 1 / -1; }
  .card-head { display: flex; align-items: center; justify-content: space-between; gap: 8px 16px; flex-wrap: wrap; }
  .link { min-height: 44px; padding: 0 14px; background: transparent; color: var(--primary); font-weight: 600; }
  .split { display: flex; gap: 4px; height: 18px; filter: var(--zone-filter); }
  .split i { flex: 1 1 0; min-width: 4px; border-radius: 6px; }
  .zones { display: grid; gap: 8px; margin: 0; padding: 0; list-style: none; }
  .zones li { display: flex; align-items: center; gap: 10px; }
  .zones i { flex: none; width: 12px; height: 12px; border-radius: 50%; filter: var(--zone-filter); }
  .name { flex: 1; min-width: 0; }
  .zones b { font-weight: 700; font-variant-numeric: tabular-nums; }
  .target { width: 11.5rem; text-align: right; color: var(--muted); font-size: 0.88rem; }
  .target.off { color: var(--warn); }
  .goal > div:first-child { display: flex; justify-content: space-between; margin-bottom: 8px; font-variant-numeric: tabular-nums; }
  .goal b { font-weight: 700; }
  .track { height: 8px; border-radius: 4px; background: var(--highest); overflow: hidden; }
  .track i { display: block; height: 100%; border-radius: 4px; background: var(--primary); }
  .rows { display: grid; gap: 3px; }
  @media (max-width: 1000px) { .grid { grid-template-columns: minmax(0, 1fr); } .form dl { margin-left: 0; } }
  .curve { display: flex; flex-direction: column; gap: 12px; }
  .cphead { display: flex; align-items: flex-end; flex-wrap: wrap; gap: 8px 48px; }
  .cphead p { margin: 0; }
  .wprime { display: flex; flex-direction: column; color: var(--muted); }
  .wprime b { font-size: 1.8rem; line-height: 1.2; color: var(--text); }
  .from { margin-left: auto; max-width: 18rem; font-size: 0.92rem; }
</style>
