<script lang="ts">
  // The start screen: the week with today open. A strip of seven days (tap: go to the day; swipe: other
  // weeks), today's session with Start and Change, then what is coming up to the seventh day, where My
  // time opens. After a change the days it altered are outlined, with Undo. The goals (D-68), form,
  // maintenance and the trainer follow. A session the plan eased by itself says why (D-34). Month and settings
  // open from the top.
  import { innerHeight, innerWidth } from "svelte/reactivity/window";
  import { onMount } from "svelte";
  import { dayOf, dashboard, shiftDay, type Day, type FormNow, type GoalProgress } from "../lib/analytics";
  import * as activitiesApi from "../lib/activities";
  import { blockReviews, blockSpan, blockTitle, justEnded, type BlockReview } from "../lib/blocks";
  import { STATUS_LABEL, canRide, dayChips, dayNumber, durationText, isTargetOnly, weekRowLabel, weekTotals, type DayChip } from "../lib/calendarView";
  import { longDate, signed } from "../lib/dashboardView";
  import { garminReadiness, readinessLine, type Readiness } from "../lib/garmin";
  import {
    PHASE_LABELS, WEEKDAYS, calendarRange, isPlanRace, planAdapt, sessionSkip, sessionUndoEase,
    today as fetchToday, unmatchedRides, weekDays, weekStartOf, weekdayOf, type Calendar, type Today, type TodaySession,
  } from "../lib/plan";
  import { sessionProfile, type SessionProfile } from "../lib/sessionProfile";
  import { isStrength } from "../lib/strength";
  import { openActivity } from "../lib/stores/activities.svelte";
  import { appNames } from "../lib/gateway";
  import { gateway, setGateway } from "../lib/stores/gateway.svelte";
  import { devices } from "../lib/stores/devices.svelte";
  import { garmin, onGarminSynced } from "../lib/stores/garmin.svelte";
  import { gear, refreshGear } from "../lib/stores/gear.svelte";
  import { library, refreshLibrary } from "../lib/stores/library.svelte";
  import { go } from "../lib/stores/router.svelte";
  import { session as ride, startPlannedSession } from "../lib/stores/session.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { sync } from "../lib/stores/sync.svelte";
  import { shellReady } from "../lib/shell";
  import { clearChange, lastChange, shown, undoChange } from "../lib/stores/week.svelte";
  import { FORM_TEXT, effortText, mainRide, mainSetText, weekMarks, type WeekDay } from "../lib/todayView";
  import { wasText } from "../lib/week";
  import { maintenanceDone, progressText, type TaskView } from "../lib/wear";
  import { pager, onSideways, swipeDir } from "../lib/panZoom";
  import Cog from "../lib/Cog.svelte";
  import GoalsCard from "../lib/GoalsCard.svelte";
  import Icon from "../lib/Icon.svelte";
  import InfoRow from "../lib/InfoRow.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import RecoveryCard from "../lib/RecoveryCard.svelte";
  import SessionSheet from "../lib/SessionSheet.svelte";
  import WorkoutProfile from "../lib/WorkoutProfile.svelte";

  let data = $state<Today | null>(shown.data);
  /** This week and the next one. */
  let cal = $state<Calendar | null>(shown.cal);
  /** Another week, opened by a swipe (its Monday), and its days. */
  let monday = $state<Day | null>(null);
  let other = $state<Calendar | null>(null);
  let form = $state<FormNow | null>(null);
  /** Null until read. */
  let goals = $state.raw<GoalProgress[] | null>(shown.goals);
  /** Garmin's readiness for today (D-42), read-only; null when unknown or not connected. */
  let readiness = $state<Readiness | null>(null);
  /** The training block that ended in the last seven days. */
  let ended = $state.raw<BlockReview | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let sheetId = $state<string | null>(null);
  let profile = $state<SessionProfile | null>(null);
  let profiles = $state<Record<string, SessionProfile | null>>({});

  const day = $derived(data?.date ?? dayOf());
  const at = $derived(monday ?? weekStartOf(day));
  const here = $derived(monday ? other : cal);
  const week = $derived(here ? weekMarks(here, day, at) : null);
  const totals = $derived(here ? weekTotals(here, weekDays(at), day) : null);
  const picked = $derived(mainRide(data?.sessions.filter((s) => !isStrength(s)) ?? []));
  const main = $derived(picked.main);
  const status = $derived(main?.state.status ?? null);
  /** Done on the watch after the ride (D-63). */
  const strength = $derived(data?.sessions.filter(isStrength) ?? []);
  const due = $derived(gear.overview?.alerts ?? []);
  const linked = $derived([devices.trainer, devices.controller, devices.heartRate].filter((l) => l.connected).map((l) => l.name).join(", "));

  const categoryOf = (id: string) => library.list.find((w) => w.id === id)?.category ?? null;
  interface Row { day: Day; chips: DayChip[]; was: string | null }
  const row = (c: Calendar, d: Day): Row => {
    const hit = lastChange.changed.find((x) => x.date === d);
    return { day: d, chips: dayChips(c, d, categoryOf), was: hit ? wasText(hit.was, c.sessions.filter((s) => s.date === d)) : null };
  };
  /** Tomorrow to the seventh day, or the seven days of another week. */
  const lists = $derived.by((): { title: string; rows: Row[] }[] => {
    if (monday) return other ? [{ title: "", rows: weekDays(monday).map((d) => row(other!, d)) }] : [];
    if (!cal) return [];
    const next = shiftDay(weekStartOf(day), 7);
    const rows = Array.from({ length: 6 }, (_, i) => row(cal!, shiftDay(day, i + 1)));
    return [
      { title: "Coming up", rows: rows.filter((r) => r.day < next) },
      { title: "Next week", rows: rows.filter((r) => r.day >= next) },
    ].filter((l) => l.rows.length || l.title === "Coming up");
  });
  const todayWas = $derived.by(() => {
    const hit = lastChange.changed.find((x) => x.date === day);
    return hit ? wasText(hit.was, data?.sessions ?? []) : null;
  });
  const sheet = $derived.by(() => {
    for (const c of [cal, other]) {
      const session = c?.sessions.find((s) => s.id === sheetId);
      if (c && session) {
        return {
          session, state: c.states.find((s) => s.id === sheetId) ?? null, rides: unmatchedRides(c, session.date),
          phase: c.weeks.find((w) => w.start === weekStartOf(session.date))?.phase ?? null,
        };
      }
    }
    return null;
  });

  const MARKS: Record<WeekDay["mark"], string> = { ridden: "ridden", missed: "missed", planned: "ride planned", rest: "rest" };

  $effect(() => {
    const s = main;
    let live = true;
    if (!s) profile = null;
    else sessionProfile(s, library.list).then((p) => { if (live) profile = p; }).catch(() => {});
    return () => { live = false; };
  });
  $effect(() => {
    let live = true;
    for (const c of lists.flatMap((l) => l.rows).flatMap((r) => r.chips)) {
      if (c.type === "session" && !isStrength(c.session)) sessionProfile(c.session, library.list).then((p) => { if (live) profiles[c.id] = p; }).catch(() => {});
    }
    return () => { live = false; };
  });

  async function load() {
    try {
      const t = await fetchToday();
      const from = weekStartOf(t.date);
      const [c, o] = await Promise.all([calendarRange(from, shiftDay(from, 13)), monday ? calendarRange(monday, shiftDay(monday, 6)) : null]);
      [data, cal, other, error] = [t, c, o, null];
      [shown.data, shown.cal] = [t, c];
    } catch (e) {
      error = String(e);
    }
    shellReady();
  }
  /** One week earlier or later; this week is null. */
  async function turn(dir: 1 | -1) {
    const m = shiftDay(at, 7 * dir);
    if (m === weekStartOf(day)) return backToday();
    try {
      [other, monday] = [await calendarRange(m, shiftDay(m, 6)), m];
    } catch (e) {
      note = String(e);
    }
  }
  function backToday() {
    [monday, other] = [null, null];
  }
  async function loadForm() {
    const d = await dashboard(42).catch(() => null);
    form = d?.form ?? null;
    if (d) goals = shown.goals = d.goals;
    readiness = await garminReadiness(dayOf()).catch(() => null);
  }
  /** What is stored, then again when the plan has adapted (a new day, new rides). */
  async function refresh() {
    void loadForm();
    await load();
    if (data?.hasPlan && (await planAdapt())) await load();
  }

  onMount(() => {
    void refreshLibrary();
    void refreshGear(true);
    void refresh();
    blockReviews().then((r) => (ended = justEnded(r, day))).catch(() => {});
    // A Garmin sync may mark sessions done (imported rides) and brings today's readiness.
    return onGarminSynced(() => void refresh());
  });

  async function run(f: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    note = null;
    try {
      await f();
    } catch (e) {
      note = String(e);
    }
    busy = false;
  }
  const change = (f: () => Promise<unknown>) => run(async () => {
    await f();
    clearChange();
    await load();
  });
  const undo = () => run(async () => {
    await undoChange();
    await load();
  });
  const start = (s: TodaySession) => run(async () => {
    await startPlannedSession(s.id);
    if (ride.error) note = ride.error;
  });
  const undoEase = (s: TodaySession) => change(() => sessionUndoEase(s.id));
  const unskip = (s: TodaySession) => change(() => sessionSkip(s.id, false));
  const seeRide = (id: string) => run(async () => openActivity(await activitiesApi.get(id)));
  const taskDone = (t: TaskView) => run(async () => {
    await maintenanceDone(t.id, Date.now(), null);
    await refreshGear();
    note = `${t.name}: marked done today.`;
  });

  const open = (c: DayChip) => {
    const id = c.type === "activity" ? c.id : c.state?.activityId;
    if (id) void seeRide(id);
    else sheetId = c.id;
  };
  /** A day of the strip: today's card, its row, or a past day's ride. */
  function toDay(d: Day) {
    if (d === day) return window.scrollTo({ top: 0, behavior: "smooth" });
    const el = document.getElementById(`day-${d}`);
    if (el) return el.scrollIntoView({ behavior: "smooth", block: "center" });
    const c = here && dayChips(here, d, categoryOf)[0];
    if (c) open(c);
    else note = `${longDate(d)}: nothing planned or ridden.`;
  }

  // A sideways swipe or scroll on the strip turns the week.
  const wheelWeek = pager((dir) => void turn(dir));
  let from: { x: number; y: number } | null = null;
  const swipeStart = (e: PointerEvent) => (from = { x: e.clientX, y: e.clientY });
  function swipeEnd(e: PointerEvent) {
    const dir = from ? swipeDir(e.clientX - from.x, e.clientY - from.y) : 0;
    from = null;
    if (dir) void turn(dir);
  }

  /** The line under another of today's sessions. */
  const sub = (s: TodaySession) => {
    const st = s.state.status;
    if (st !== "today" && st !== "planned") return `${durationText(s.durationMin)}, ${STATUS_LABEL[st].toLowerCase()}`;
    return isStrength(s) ? `${durationText(s.durationMin)}, on your watch` : effortText(s);
  };
  const chipSub = (c: DayChip) => {
    const s = c.type === "session" ? c : null;
    if (s && isStrength(s.session)) return `${durationText(c.durationMin)}, on your watch`;
    return [
      durationText(c.durationMin), c.tss != null && `${c.tss} TSS`,
      s && s.status !== "planned" && s.status !== "today" && STATUS_LABEL[s.status].toLowerCase(),
      s?.eased && "eased", s?.movedFrom && `moved from ${s.movedFrom}`,
    ].filter(Boolean).join(", ");
  };

  const wide = $derived((innerWidth.current ?? 0) >= 840);
  /** A phone on its side: today's session comes first, then the week, form and trainer under it. */
  const sideways = $derived(wide && (innerHeight.current ?? 900) < 500);
</script>

<div class="notices">
  {#if garmin.status?.connected && garmin.status.authExpired}
    <InfoRow icon="info" warn title="Garmin sign-in expired">
      {#snippet end()}<button onclick={() => go("settings", false, "garmin")}>Reconnect</button>{/snippet}
    </InfoRow>
  {/if}
  {#if sync.status?.configured && sync.status.authFailed}
    <InfoRow icon="info" warn title="Sync sign-in failed">
      {#snippet end()}<button onclick={() => go("settings", false, "sync")}>Fix</button>{/snippet}
    </InfoRow>
  {/if}
  <RecoveryCard />
  {#if error}<p class="error">{error}</p>{/if}
  {#if note}<p class="muted" role="status">{note}</p>{/if}
</div>

{#snippet strip()}
    {#if week}
      <div class="strip" role="group" aria-label="Days of the week" {@attach onSideways(wheelWeek)} onpointerdown={swipeStart} onpointerup={swipeEnd} onpointercancel={() => (from = null)}>
        <button class="turn" aria-label="Earlier week" onclick={() => turn(-1)}><Icon name="left" size={20} /></button>
        {#each week as d (d.day)}
          <button class="d {d.mark}" class:now={d.today} aria-label={`${longDate(d.day)}: ${MARKS[d.mark]}${d.today ? ", today" : ""}`} aria-current={d.today ? "date" : undefined} onclick={() => toDay(d.day)}>
            {d.name}<b>{#if d.mark === "ridden"}<Icon name="check" size={18} />{:else}{dayNumber(d.day)}{/if}</b>
          </button>
        {/each}
        <button class="turn" aria-label="Later week" onclick={() => turn(1)}><Icon name="chevron" size={20} /></button>
      </div>
    {/if}
{/snippet}

{#snippet objectives()}
  {#if data && !monday && goals?.length}<GoalsCard {goals} today={day} units={settings.prefs.units} onedit={() => go("settings", false, "goals")} />{/if}
{/snippet}

{#snippet rows()}
    {#if !monday}
    <div class="rows">
      {#if form}
        <InfoRow icon="progress" title={`Form ${signed(form.formPct)} %`} onclick={() => go("dashboard")}
          sub={FORM_TEXT[form.band] + (readiness ? `. ${readinessLine(readiness)}` : "")} />
      {/if}
      {#if ended}
        <InfoRow icon="check" title={`Your ${blockTitle(ended).toLowerCase()} is done`} sub={`${blockSpan(ended)}. See what changed`} onclick={() => go("block")} />
      {/if}
      {#if goals && !goals.length}
        <InfoRow icon="goal" title="Set a goal" sub="Distance, time or climbing for the month or the year" onclick={() => go("settings", false, "goals")} />
      {/if}
      {#each due.slice(0, 1) as t (t.id)}
        <InfoRow icon="wrench" warn title={t.name} onclick={() => go("gear")}
          sub={`${t.targetName}, ${progressText(t, settings.prefs.units)}${due.length > 1 ? `, and ${due.length - 1} more` : ""}`}>
          {#snippet end()}<button disabled={busy} onclick={() => taskDone(t)}>Done</button>{/snippet}
        </InfoRow>
      {/each}
      {#if data?.hasPlan && settings.loaded && settings.training.strength && !settings.training.equipment}
        <InfoRow icon="scale" title="What can you train with?" sub="Weights, bands, a bar: strength sessions follow" onclick={() => go("strength")} />
      {/if}
      {#if gateway.on}
        <InfoRow icon="controller" title="Buttons go to another app" sub={gateway.apps.length ? `Connected to ${appNames(gateway.apps)}` : `Waiting for it to connect to ${gateway.name}`} onclick={() => go("settings", false, "controller")}>
          {#snippet end()}<button disabled={gateway.busy} onclick={() => setGateway(false)}>Stop</button>{/snippet}
        </InfoRow>
      {/if}
      <InfoRow icon="trainer" title={devices.trainer.connected ? "Trainer connected" : "No trainer connected"}
        sub={linked || "Connect devices"} onclick={() => go("settings", false, "devices")} />
    </div>
    {/if}
{/snippet}

<div class="today">
  <div class="lead">
    <header>
      <div class="title">
        <h1>{weekRowLabel(at, day)}</h1>
        {#if totals}<p class="muted">{Math.round(totals.doneTss)}{totals.plannedTss > totals.doneTss ? ` of ${Math.round(totals.plannedTss)}` : ""} TSS{#if totals.week}{`, ${PHASE_LABELS[totals.week.phase].toLowerCase()} week`}{/if}</p>{/if}
      </div>
      {#if monday}<button class="tonal" onclick={backToday}>Today</button>{/if}
      <button class="round" aria-label="Month and history" title="Month and history" onclick={() => go("calendar")}><Icon name="calendar" /></button>
      <button class="round" aria-label="Settings" title="Settings" onclick={() => go("settings")}><Icon name="settings" /></button>
    </header>

    {#if !sideways}{@render strip()}{/if}

    {#if data && !monday}
    <div class="hub" class:changed={!!todayWas}>
      {#if main}
        {@const s = main}
        <div class="top">
          <Cog size={48}><Icon name={status === "done" ? "check" : status === "skipped" ? "calendar" : "play"} size={24} /></Cog>
          <span class="state">{status === "today" || status === "planned" ? `Today, ${longDate(day)}` : `Today, ${STATUS_LABEL[s.state.status].toLowerCase()}`}</span>
          <MenuButton label="More" items={[
            { label: "Details", onclick: () => (sheetId = s.id) },
            { label: "Ride something else", onclick: () => go("library") },
          ]} />
        </div>
        <h2 class:skipped={s.skipped}>{s.title}</h2>
        <p class="effort">
          {effortText(s)}{#if status === "done" && s.state.doneTss != null}{" planned, "}{Math.round(s.state.doneTss)} ridden{/if}.
          {mainSetText(profile, settings.ftpW) ?? ""}
        </p>
        {#if todayWas}<p class="hint">Changed: {todayWas}.</p>{/if}
        {#if s.easedFrom}<p class="hint">Eased from {s.easedFrom.title}.{#if s.autoNote}{" "}{s.autoNote}{/if}</p>{/if}
        {#if status !== "done" && !s.skipped}
          {#each s.signals as g (g.kind)}<p class="hint warn">{g.message}</p>{/each}
        {/if}
        <div class="chart">{#if profile && !(isTargetOnly(s) && !s.easedFrom)}<WorkoutProfile segments={profile.segments} durationS={profile.durationS} ftpLine />{/if}</div>
        <div class="actions">
          {#if status === "done"}
            {#if s.state.activityId}{@const id = s.state.activityId}<button class="primary" disabled={busy} onclick={() => seeRide(id)}>See the ride</button>{/if}
          {:else if s.skipped}
            <button class="primary" disabled={busy} onclick={() => unskip(s)}>Unskip</button>
          {:else}
            {#if canRide(s)}<button class="primary" disabled={busy} onclick={() => start(s)}><Icon name="play" />Start</button>{/if}
            {#if s.easedFrom && !isPlanRace(s)}<button disabled={busy} onclick={() => undoEase(s)}>Undo easier</button>{/if}
            <button onclick={() => (sheetId = s.id)}>{isPlanRace(s) ? "Details" : "Change"}</button>
          {/if}
        </div>
      {:else if data.hasPlan}
        <div class="top"><Cog size={48}><Icon name="calendar" size={24} /></Cog><span class="state">{`Today, ${longDate(day)}`}</span></div>
        <h2>{strength.length ? "Strength only" : "Rest day"}</h2>
        {#if todayWas}<p class="hint">Changed: {todayWas}.</p>{/if}
        {#if data.next}<p class="effort">Next: {data.next.title}, {longDate(data.next.date)}.</p>{/if}
        <div class="actions">
          <button onclick={() => go("library")}>Ride anyway</button>
        </div>
      {:else}
        <div class="top"><Cog size={48}><Icon name="calendar" size={24} /></Cog><span class="state">No training plan</span></div>
        <h2>Build a plan around your week</h2>
        <p class="effort">Set your goal and the days you can ride. The plan adapts as you go.</p>
        <div class="actions">
          <button class="primary" onclick={() => go("plan")}>Create a training plan</button>
          <button onclick={() => go("library")}>Pick a workout</button>
        </div>
      {/if}
    </div>
      {#each [...picked.others, ...strength] as s (s.id)}
        <div class="then"><InfoRow icon={isStrength(s) ? "watch" : "calendar"} title={isStrength(s) && main && s.state.status === "today" ? `Then: ${s.title}` : s.title} sub={sub(s)} onclick={() => (sheetId = s.id)} /></div>
      {/each}
    {/if}
    {#if sideways}{@render strip()}{@render rows()}{/if}
    {#if wide}{@render objectives()}{/if}
  </div>

  <div class="more">
    {#each lists as l, i (l.title)}
      <section aria-label={l.title || weekRowLabel(at, day)}>
        {#if l.title}
          <div class="sect"><h2>{l.title}</h2>{#if !i && data?.hasPlan}<button class="tonal" onclick={() => go("week")}>My time</button>{/if}</div>
        {/if}
        <ol class="list">
          {#each l.rows as r (r.day)}
            <li id={`day-${r.day}`} class:changed={r.was} class:past={r.day < day}>
              <span class="date">{WEEKDAYS[weekdayOf(r.day)]}<b>{dayNumber(r.day)}</b></span>
              <div class="what">
                {#each r.chips as c (c.id)}
                  <button class:lift={c.type === "session" && isStrength(c.session)} class:off={c.type === "session" && c.status === "skipped"} onclick={() => open(c)}>
                    <span class="text"><b>{c.title}</b><span class:warn={c.type === "session" && c.status === "missed"}>{chipSub(c)}</span></span>
                    {#if profiles[c.id]?.segments.length}{@const p = profiles[c.id]!}<span class="mini"><WorkoutProfile segments={p.segments} durationS={p.durationS} /></span>{/if}
                  </button>
                {:else}<span class="rest">{r.day < day ? "Nothing" : "Rest"}</span>{/each}
                {#if r.was}<span class="was">{r.was}</span>{/if}
              </div>
            </li>
          {/each}
        </ol>
      </section>
    {/each}

    {#if !wide}{@render objectives()}{/if}
    {#if !sideways}{@render rows()}{/if}
  </div>
</div>

{#if lastChange.text}
  <div class="toast" role="status">
    <span>{lastChange.text}</span>
    {#if lastChange.undo}<button disabled={busy} onclick={undo}>Undo</button>{/if}
    <button class="x" aria-label="Close" onclick={clearChange}><Icon name="close" size={20} /></button>
  </div>
{/if}

{#if sheet}
  <SessionSheet session={sheet.session} sessionState={sheet.state} phase={sheet.phase} rides={sheet.rides} start={sheet.session.id !== main?.id}
    onclose={() => (sheetId = null)}
    onchanged={async (s) => { if (!s) sheetId = null; else clearChange(); await load(); }} />
{/if}

<style>
  .notices { display: grid; gap: 12px; }
  .notices:not(:empty) > :global(:last-child) { margin-bottom: 20px; }
  .notices p { margin: 0; }
  .notices button, .rows button { min-height: 48px; background: transparent; border-color: var(--outline); }

  header { display: flex; align-items: center; gap: 8px; }
  .title { flex: 1; min-width: 0; }
  h1 { margin: 0; font-size: 1.9rem; }
  .title p { margin: 0; }
  .round { flex: none; display: grid; place-items: center; width: 48px; height: 48px; padding: 0; }
  .tonal { min-height: 48px; background: var(--secondary-container); color: var(--on-secondary-container); font-weight: 600; }

  .strip { display: flex; justify-content: space-between; margin: 14px 0 16px; touch-action: pan-y; user-select: none; -webkit-user-select: none; }
  .strip button { flex: 1; display: grid; justify-items: center; gap: 5px; min-width: 0; padding: 2px 0; border-radius: 14px; background: transparent; color: var(--muted); font-size: 0.82rem; }
  .strip b { display: grid; place-items: center; width: 38px; height: 38px; border-radius: 50%; border: 2px solid var(--line); color: var(--text); font-size: 0.94rem; font-weight: 600; }
  .strip .rest b { background: var(--high); border-color: transparent; color: var(--muted); }
  .strip .ridden b { background: var(--primary); border-color: transparent; color: var(--on-primary); }
  .strip .missed b { border-style: dashed; border-color: var(--warn); }
  .strip .now { color: var(--text); font-weight: 700; }
  .strip .now b { border-color: var(--now); }
  .strip .now:not(.ridden):not(.rest) b { background: var(--primary-container); color: var(--on-primary-container); }
  .strip .turn { display: none; }

  .hub { padding: 20px; border-radius: 32px; background: var(--primary-container); color: var(--on-primary-container); }
  .hub.changed { box-shadow: inset 0 0 0 2px var(--now); }
  .top { display: flex; align-items: center; gap: 14px; }
  .state { flex: 1; font-weight: 600; }
  .hub h2 { margin: 12px 0 0; font-size: 1.7rem; line-height: 1.2; font-weight: 700; letter-spacing: -0.01em; overflow-wrap: anywhere; }
  .hub h2.skipped { text-decoration: line-through; }
  .effort { margin: 4px 0 0; }
  .hint { margin: 8px 0 0; }
  .hint.warn { padding: 10px 16px; border-radius: 16px; background: var(--low); color: var(--warn); }
  /* Its room is kept while the profile is computed. */
  .chart { height: 84px; margin-top: 16px; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 16px; }
  .actions button {
    flex: 1; display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 56px; padding: 0 16px; border-radius: 28px;
    font-weight: 600; white-space: nowrap; background: transparent; color: inherit; border-color: currentColor;
  }
  .actions .primary { background: var(--primary); color: var(--on-primary); border-color: transparent; font-size: 1.06rem; }
  .then { margin-top: 8px; }

  .sect { display: flex; align-items: center; justify-content: space-between; min-height: 48px; margin: 18px 0 8px; }
  .sect h2 { margin: 0; font-size: 1.06rem; }
  .list { display: grid; gap: 3px; margin: 0; padding: 0; list-style: none; }
  .list li { display: flex; align-items: center; gap: 6px; min-height: 64px; padding-left: 12px; border-radius: 8px; background: var(--low); }
  .list li:first-child { border-top-left-radius: 24px; border-top-right-radius: 24px; }
  .list li:last-child { border-bottom-left-radius: 24px; border-bottom-right-radius: 24px; }
  .list li.changed { box-shadow: inset 0 0 0 2px var(--now); }
  .date { flex: none; width: 2.4rem; color: var(--muted); text-align: center; font-size: 0.8rem; line-height: 1.2; }
  .date b { display: block; color: var(--text); font-size: 1.12rem; }
  .what { flex: 1; min-width: 0; }
  .what button { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 60px; padding: 8px 14px 8px 10px; border-radius: inherit; background: transparent; text-align: left; font-weight: 400; }
  .what button.lift { min-height: 48px; padding-block: 2px 8px; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .text b { font-weight: 600; }
  .text span { color: var(--muted); font-size: 0.88rem; }
  .text .warn { color: var(--warn); }
  .off b { text-decoration: line-through; }
  .mini { flex: none; width: 60px; height: 28px; pointer-events: none; }
  .rest { display: block; padding: 0 10px; color: var(--muted); }
  .was { display: block; padding: 0 10px 8px; font-size: 0.88rem; font-weight: 600; color: var(--now); }
  .rest + .was { padding-bottom: 0; }

  .rows { display: grid; gap: 3px; margin-top: 24px; }
  .rows > :global(*) { --row-radius: 8px; }
  .rows > :global(:first-child) { --row-radius: 24px 24px 8px 8px; }
  .rows > :global(:last-child) { --row-radius: 8px 8px 24px 24px; }
  .rows > :global(:only-child) { --row-radius: 24px; }

  .toast {
    position: fixed; z-index: 7; left: calc(var(--nav-w) + 12px); right: 12px; bottom: calc(var(--nav-h) + 12px); max-width: 560px; margin: 0 auto;
    display: flex; align-items: center; gap: 4px; padding: 6px 6px 6px 18px; border-radius: 20px; background: var(--now); color: var(--bg);
  }
  .toast span { flex: 1; line-height: 1.3; }
  .toast button { min-height: 48px; padding: 0 14px; background: transparent; color: inherit; font-weight: 700; }
  .toast .x { display: grid; place-items: center; width: 44px; padding: 0; }

  /* A wide window: the week and today on the left, the days on the right. */
  @media (min-width: 840px) {
    .today { display: grid; grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr); gap: 32px; align-items: start; }
    .strip .turn { display: grid; place-items: center; flex: none; width: 40px; }
    .hub { padding: 28px; }
    .chart { height: 160px; }
    .more > section:first-child .sect { margin-top: 0; }
  }
  @media (min-width: 840px) and (max-height: 499px) {
    header { margin-bottom: 12px; }
    .hub { padding: 20px; }
    .chart { height: 84px; }
    .rows { margin-top: 0; }
  }
</style>
