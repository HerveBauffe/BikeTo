<script lang="ts">
  // After a ride, in one centred column: the load against the plan and the week, the effort, the
  // workout as ridden and the figures of the activity saved by Rust (`ride:recorded`). Done stays
  // at the bottom of the screen. After an FTP-test session the estimated FTP is offered with Use (stores it; applies from the next ride).
  import { clock, num } from "../lib/format";
  import Cog from "../lib/Cog.svelte";
  import Icon from "../lib/Icon.svelte";
  import InfoRow from "../lib/InfoRow.svelte";
  import RideVerdict from "../lib/RideVerdict.svelte";
  import RpePicker from "../lib/RpePicker.svelte";
  import WorkoutChart from "../lib/WorkoutChart.svelte";
  import { session, leave } from "../lib/stores/session.svelte";
  import { openActivity, rate } from "../lib/stores/activities.svelte";
  import { settings, saveRider } from "../lib/stores/settings.svelte";
  import { refreshGear } from "../lib/stores/gear.svelte";
  import { workoutFit, type ActivityWorkout } from "../lib/activities";
  import { activityLoad, dayOf } from "../lib/analytics";
  import { durationText, weekTotals } from "../lib/calendarView";
  import { isOpenEnded } from "../lib/chart";
  import { activityFtpEstimate, calendarRange, weekDays, type Calendar, type FtpEstimate } from "../lib/plan";
  import { distance, distanceUnit } from "../lib/settings";
  import { weekLoads } from "../lib/todayView";
  import { maintenanceDone, progressText, type TaskView } from "../lib/wear";
  import { rideInsight, type Verdict } from "../lib/rideInsight";
  import { fitSummary } from "../lib/workoutFit";

  const s = $derived(session.summary);
  const recorded = $derived(session.recorded);
  const activity = $derived(recorded?.activity ?? null);

  const load = $derived(activity && activityLoad(activity));
  const open = $derived(session.info ? isOpenEnded(session.info.segments) : false);

  let planned = $state<ActivityWorkout | null>(null);
  let cal = $state<Calendar | null>(null);
  const plannedTss = $derived(planned?.plannedTss ?? activity?.plannedTss ?? null);
  const today = dayOf();
  const week = $derived(cal ? weekTotals(cal, weekDays(today), today) : null);
  const loads = $derived(cal ? weekLoads(cal, today) : []);
  const left = $derived(week ? Math.max(0, week.plannedTss - week.doneTss) : 0);

  // Asked again once the ride is rated: the effort is part of it.
  let verdict = $state<Verdict | null>(null);
  const loadVerdict = (id: string) => rideInsight(id).then((i) => (verdict = i.verdict)).catch(() => (verdict = null));
  async function rated(id: string, rpe: number) {
    await rate(id, rpe);
    void loadVerdict(id);
  }

  let estimate = $state<FtpEstimate | null>(null);
  let ftpNote = $state<string | null>(null);
  let estimatedFor: string | null = null;
  $effect(() => {
    const id = activity?.id;
    if (!id || estimatedFor === id) return;
    estimatedFor = id;
    activityFtpEstimate(id).then((e) => (estimate = e)).catch(() => (estimate = null));
    void loadVerdict(id);
    workoutFit(id).then((f) => (planned = f.workout)).catch(() => (planned = null));
    const days = weekDays(today);
    calendarRange(days[0], days[6]).then((c) => (cal = c)).catch(() => (cal = null));
  });

  async function useFtp() {
    if (!estimate) return;
    try {
      // dated the test day (D-50), so the rides before it keep their FTP
      const from = activity ? dayOf(activity.startTime) : undefined;
      await saveRider({ ftpW: estimate.ftpW, weightKg: settings.weightKg }, { from, source: "ftpTest" });
      ftpNote = `FTP set to ${estimate.ftpW} W. Update your FTP in Garmin Connect too, or the next Garmin sync will replace it.`;
    } catch (e) {
      ftpNote = String(e);
    }
  }

  /** Tasks marked done here. */
  let doneTasks = $state<string[]>([]);
  let taskError = $state<string | null>(null);
  async function taskDone(t: TaskView) {
    taskError = null;
    try {
      await maintenanceDone(t.id, Date.now(), null);
      doneTasks = [...doneTasks, t.id];
      void refreshGear();
    } catch (e) {
      taskError = String(e);
    }
  }

  async function seeRide() {
    const a = activity;
    await leave();
    if (a) openActivity(a);
  }

  interface Stat { label: string; value: string; unit: string; sub?: string | null }
  const stats = $derived.by((): Stat[] => {
    const a = activity;
    if (!a) return [];
    const u = settings.prefs.units;
    return [
      { label: "Normalized power", value: num(a.npW), unit: "W", sub: a.if != null ? `intensity ${num(a.if, 2)}` : null },
      { label: "Average power", value: num(a.avgPowerW), unit: "W", sub: a.maxPowerW != null ? `max ${num(a.maxPowerW)}` : null },
      { label: "Average heart rate", value: num(a.avgHrBpm), unit: "bpm", sub: a.maxHrBpm ? `max ${a.maxHrBpm}` : null },
      { label: "Average cadence", value: num(a.avgCadenceRpm), unit: "rpm" },
      { label: "Work", value: num(a.kj), unit: "kJ", sub: a.distanceM != null ? `${distance(a.distanceM, u)} ${distanceUnit(u)}` : null },
      { label: "Riding time", value: clock(a.movingS), unit: "", sub: a.durationS - a.movingS >= 1 ? `total ${clock(a.durationS)}` : null },
    ];
  });
</script>

<div class="summary">
  <header>
    <Cog size={88} fill={s?.completed ? "var(--primary)" : "var(--primary-container)"}>
      <span class="badge" class:early={!s?.completed}><Icon name={s?.completed || activity ? "check" : "stop"} size={42} /></span>
    </Cog>
    <h1>{s?.completed ? "Workout complete" : "Ride ended"}</h1>
    <p class="muted">{s?.name ?? ""}{#if activity}, {durationText(activity.movingS / 60)}{/if}</p>
  </header>

  {#if activity}
    <section class="load" aria-label="Load">
      <p class="tss"><b>{load ? Math.round(load.value) : "—"}</b> TSS{load?.source === "hrTss" ? " from heart rate" : ""}{plannedTss ? `, ${Math.round(plannedTss)} planned` : ""}</p>
      {#if !load}<p>Load needs power and your FTP, or heart rate and your maximum.</p>{/if}
      {#if week && loads.length}
        <div class="week">
          <div class="bars" aria-hidden="true">{#each loads as l, i (i)}<i style:flex-grow={l}></i>{/each}{#if left > 0}<i class="left" style:flex-grow={left}></i>{/if}</div>
          <p>{Math.round(week.doneTss)}{left > 0 ? ` of ${Math.round(week.plannedTss)}` : ""} TSS this week</p>
        </div>
      {/if}
    </section>

    {#if verdict}<section class="block" aria-label="In short"><RideVerdict {verdict} /></section>{/if}

    <section class="block"><RpePicker value={activity.rpe} onpick={(v) => rated(activity.id, v)} /></section>

    {#if estimate}
      <div class="ftp" role="group" aria-label="Estimated FTP">
        <div>
          <b>Estimated FTP: {estimate.ftpW} W</b>
          <span>{ftpNote ?? `0.75 × your best minute, ${Math.round(estimate.best60W)} W. Your FTP is ${settings.ftpW} W.`}</span>
        </div>
        <button class="primary" disabled={settings.ftpW === estimate.ftpW} onclick={useFtp}>Use</button>
      </div>
    {/if}

    {#if session.info && session.trace.length > 1}
      <section class="block">
        <h2>{(planned && fitSummary(planned.fit)) ?? (open ? "Power" : "Planned and ridden")}</h2>
        <div class="chart"><WorkoutChart info={session.info} elapsedS={session.state?.elapsedS ?? 0} trace={session.trace} done /></div>
      </section>
    {/if}

    <dl class="stats">
      {#each stats as x (x.label)}
        <div><dt>{x.label}</dt><dd><b>{x.value}</b> {x.unit}{#if x.sub}<span>{x.sub}</span>{/if}</dd></div>
      {/each}
    </dl>

    {#if recorded?.alerts?.length}
      <div class="tasks" role="status">
        {#each recorded.alerts as t (t.id)}
          {@const done = doneTasks.includes(t.id)}
          <InfoRow icon={done ? "check" : "wrench"} warn={!done} title={t.name} sub={done ? "Marked done today" : `${t.targetName}, ${progressText(t, settings.prefs.units)}`}>
            {#snippet end()}{#if !done}<button onclick={() => taskDone(t)}>Done</button>{/if}{/snippet}
          </InfoRow>
        {/each}
      </div>
      {#if taskError}<p class="error">{taskError}</p>{/if}
    {/if}
  {:else if recorded}
    <p class="note">{recorded.note ?? "Nothing was saved."}{#if s}{" Ride time "}{clock(s.totalS)}.{/if}</p>
  {:else}
    <p class="note muted" role="status">Saving the ride…</p>
  {/if}

  <div class="actions">
    {#if activity}<button onclick={seeRide}>See the ride</button>{/if}
    <button class="primary" onclick={leave}>Done</button>
  </div>
</div>

<style>
  .summary { display: flex; flex-direction: column; gap: 12px; max-width: 600px; min-height: calc(100dvh - 2.25rem - var(--safe-t) - var(--safe-b)); margin: 0 auto; }
  p, h1, h2 { margin: 0; }
  header { display: flex; flex-direction: column; align-items: center; padding: 20px 0 12px; text-align: center; }
  .badge { display: flex; }
  .badge.early { color: var(--on-primary-container); }
  h1 { margin-top: 16px; font-size: 1.9rem; }
  header p { margin-top: 4px; }

  .load { display: flex; flex-direction: column; gap: 18px; padding: 20px 20px 18px; border-radius: 32px; background: var(--primary-container); color: var(--on-primary-container); text-align: center; }
  .tss { font-size: 1.06rem; font-weight: 600; }
  .tss b { font-size: 3.5rem; line-height: 1; font-weight: 800; letter-spacing: -0.03em; }
  .week { display: grid; gap: 8px; }
  .bars { display: flex; gap: 3px; }
  .bars i { flex: 1 1 0; min-width: 4px; height: 8px; border-radius: 4px; background: var(--primary); }
  .bars .left { background: color-mix(in srgb, currentColor 20%, transparent); }

  .block { padding: 18px 20px 20px; border-radius: 24px; background: var(--low); --bg: var(--low); }
  h2 { font-size: 1.06rem; color: var(--muted); }
  .chart { height: 160px; margin-top: 12px; }
  .ftp { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 16px 16px 16px 20px; border-radius: 24px; background: var(--primary-container); color: var(--on-primary-container); }
  .ftp div { display: flex; flex-direction: column; }
  .ftp b { font-size: 1.12rem; }
  .ftp button { flex: none; min-height: 48px; }

  .stats { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 3px; margin: 0; overflow: hidden; border-radius: 24px; }
  .stats div { padding: 14px 20px; border-radius: 8px; background: var(--low); }
  dt, dd { color: var(--muted); font-size: 0.88rem; }
  dd { margin: 0; font-variant-numeric: tabular-nums; }
  dd b { font-size: 1.5rem; line-height: 1.3; font-weight: 700; color: var(--text); }
  dd span { display: block; }
  .tasks { display: grid; gap: 3px; }
  .tasks button { min-height: 48px; background: transparent; border-color: var(--outline); }
  .note { text-align: center; }

  .actions { position: sticky; bottom: 0; display: flex; gap: 8px; margin: auto -1rem calc(-1.5rem - var(--safe-b)); padding: 12px 1rem calc(12px + var(--safe-b)); background: var(--bg); }
  .actions button { flex: 1; min-height: 56px; border-radius: 28px; font-weight: 600; }
  .actions button:not(.primary) { background: var(--secondary-container); color: var(--on-secondary-container); }
  .actions .primary { font-size: 1.06rem; }
</style>
