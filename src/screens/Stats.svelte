<script module lang="ts">
  import type { SportFilter as Sport, Stats as Data } from "../lib/analytics";
  /** The totals read last, by sport, shown again at once while they refresh. */
  const kept = new Map<Sport, Data>();
  let lastSport: Sport = "cycling";
</script>

<script lang="ts">
  // The Totals view of Progress (D-58): monthly, yearly and weekly totals for a sport and a metric.
  // The years picked at the top are the ones the monthly and yearly charts compare.
  // Rust (`analytics_stats`) adds everything up; this lays it out.
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { analyticsStats, dayOf, yearDay, type SportFilter, type Stats } from "../lib/analytics";
  import { onGarminSynced } from "../lib/stores/garmin.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { METRICS, formatMetric, metricValue, yearColors, type StatMetric } from "../lib/statsChart";
  import MonthlyStatsChart from "../lib/MonthlyStatsChart.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import WeeklyStatsChart from "../lib/WeeklyStatsChart.svelte";
  import YearChips from "../lib/YearChips.svelte";
  import YearsTable from "../lib/YearsTable.svelte";
  import YearlyStatsCard from "../lib/YearlyStatsCard.svelte";

  const FILTERS: Record<SportFilter, string> = {
    cycling: "Cycling", outdoor: "Outdoor", indoor: "Indoor", running: "Running", walking: "Walking", all: "All",
  };
  /** Years drawn by default. */
  const DEFAULT_YEARS = 2;

  let filter = $state<SportFilter>(lastSport);
  let metric = $state<StatMetric>("time");
  let stats = $state.raw<Stats | null>(kept.get(lastSport) ?? null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let today = $state(dayOf());
  /** Years the rider showed or hid, over the default. */
  let toggled = $state<Record<number, boolean>>({});

  const units = $derived(settings.prefs.units);
  const years = $derived((stats?.years ?? []).map((y) => y.year));
  const colors = $derived(yearColors(years));
  const shown = (y: number) => toggled[y] ?? years.indexOf(y) < DEFAULT_YEARS;
  const drawn = $derived(years.filter(shown));
  const now = $derived({ year: Number(today.slice(0, 4)), month: Number(today.slice(5, 7)), yearDay: yearDay(today) });

  /** "42h more than 2025 by today". */
  const pace = $derived.by(() => {
    const row = stats?.years.find((y) => y.toDate);
    if (!row?.previous) return null;
    const by = metricValue(row.totals, metric, units) - metricValue(row.previous, metric, units);
    return `${formatMetric(Math.abs(by), metric, units)} ${by < 0 ? "less" : "more"} than ${row.year - 1} by today`;
  });

  let request = 0;
  async function load() {
    const mine = ++request;
    loading = true;
    today = dayOf();
    try {
      let s = await analyticsStats(filter);
      if (mine !== request) return;
      // No activity of this sport: take the first that has some.
      if (s.filters.length && !s.filters.includes(filter)) {
        filter = s.filters[0];
        s = await analyticsStats(filter);
        if (mine !== request) return;
      }
      stats = s;
      kept.set(filter, s);
      lastSport = filter;
      error = null;
    } catch (e) {
      if (mine !== request) return;
      error = String(e);
    }
    loading = false;
  }

  function pick(f: SportFilter) {
    if (f === filter) return;
    filter = f;
    stats = kept.get(f) ?? stats;
    void load();
  }

  /** The last year left stays: the charts need one. */
  function toggle(y: number) {
    if (drawn.length > 1 || !shown(y)) toggled = { ...toggled, [y]: !shown(y) };
  }

  onMount(() => {
    const offSynced = onGarminSynced(() => void load());
    void load();
    const offChanged = listen("analytics:changed", () => void load());
    return () => {
      offSynced();
      void offChanged.then((f) => f());
    };
  });
</script>

{#if error}<p class="error">{error}</p>{/if}

{#if stats && !stats.years.length}
  <section class="card"><p class="muted">No activities yet. Your totals appear here after the first ride.</p></section>
{:else if stats}
  <div class="controls" style:--cols={stats.filters.length > 3 ? (stats.filters.length === 4 ? 2 : 3) : stats.filters.length}>
    <Segmented label="Sport" options={stats.filters.map((f) => ({ value: f, label: FILTERS[f] }))} value={filter} onchange={pick} />
    <Segmented label="Metric" options={METRICS} value={metric} onchange={(m) => (metric = m)} />
    <YearChips {years} {colors} {shown} ontoggle={toggle} />
  </div>

  <div class="cards" class:stale={loading}>
    <section class="card" aria-label="Monthly">
      <h2>Monthly</h2>
      <MonthlyStatsChart months={stats.months} years={drawn} {colors} {metric} {units} {now} />
    </section>
    <section class="card" aria-label="Yearly">
      <div class="card-head"><h2>Yearly</h2>{#if pace}<span class="pace">{pace}</span>{/if}</div>
      <YearlyStatsCard curves={stats.curves} years={drawn} {colors} {metric} {units} today={now} />
    </section>
    <section class="card" aria-label="Year by year">
      <h2>Year by year</h2>
      <YearsTable rows={stats.years} {units} />
    </section>
    <section class="card" aria-label="Weekly">
      <WeeklyStatsChart sport={filter} weeks={stats.weeks} {metric} {units} />
    </section>
  </div>
{:else if !error}
  <p class="muted">Reading your rides…</p>
{/if}

<style>
  .controls { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 0.6rem 1rem; margin: 0.5rem 0 1rem; }
  /* Without room for one row, the years stay under the sport. */
  @media (max-width: 1000px) {
    .controls :global(.chips) { order: 1; }
    .controls :global(.seg:nth-child(2)) { order: 2; }
  }
  /* On a phone the sports fill even rows of two or three, and the metrics one. */
  @media (max-width: 700px) {
    .controls :global(.seg) { display: grid; flex: 1 0 100%; grid-template-columns: repeat(3, minmax(0, 1fr)); }
    .controls :global(.seg:first-child) { grid-template-columns: repeat(var(--cols), minmax(0, 1fr)); }
    .controls :global(.seg:first-child button:not(.on)) { border-radius: 14px; }
    .controls :global(.seg button) { padding: 0.4rem 0.5rem; }
  }
  .cards { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; transition: opacity 0.15s; }
  .cards.stale { opacity: 0.6; }
  .card-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 0.4rem 1rem; margin-bottom: 0.6rem; }
  .card-head h2 { margin: 0; }
  .pace { color: var(--muted); font-size: 0.92rem; }
  h2 { margin: 0 0 0.6rem; font-size: 1.12rem; }
  .controls :global(.chips) { flex: 1 0 100%; }
</style>
