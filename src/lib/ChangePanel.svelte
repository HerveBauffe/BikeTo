<script lang="ts">
  // Changing one planned ride: "Less time" (the session rebuilt shorter, on its day) or "Another day"
  // (with what each day has), then Easier and Skip. Every choice is tried on the plan before it is made.
  import type { Day } from "./analytics";
  import { dayNumber, durationText } from "./calendarView";
  import Icon from "./Icon.svelte";
  import { WEEKDAYS, weekdayOf, type PlannedSession } from "./plan";
  import { stepRide } from "./planWizard";
  import Segmented from "./Segmented.svelte";
  import { mainSetText } from "./todayView";
  import { sessionProfile, type SessionProfile } from "./sessionProfile";
  import { library } from "./stores/library.svelte";
  import { settings } from "./stores/settings.svelte";
  import { makeChange } from "./stores/week.svelte";
  import { canShorten, sessionDays, shortTimes, weekPreview, weekdayName, type DayOption, type WeekChange, type WeekPreview } from "./week";
  import WorkoutProfile from "./WorkoutProfile.svelte";

  let { session, inWindow, canMove, canEase, ondone }: {
    session: PlannedSession;
    /** Within the next 7 days: only those have a time of their own. */
    inWindow: boolean;
    canMove: boolean;
    canEase: boolean;
    /** The change is made and stored. */
    ondone: () => void;
  } = $props();

  const times = $derived(shortTimes(session.durationMin));
  const less = $derived(inWindow && canShorten(session) && times.length > 0);
  let picked = $state<"less" | "move" | null>(null);
  const tab = $derived(picked ?? (less ? "less" : "move"));

  let minutes = $state<number | null>(null);
  let custom = $state(false);
  let seen = $state<WeekPreview | null>(null);
  let profile = $state<SessionProfile | null>(null);
  let days = $state<DayOption[] | null>(null);
  let day = $state<Day | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  /** The session as it would be. */
  const after = $derived(seen?.window.days.flatMap((d) => d.sessions).find((s) => s.id === session.id) ?? null);
  const drawn = $derived(minutes != null && after ? after : session);
  const others = $derived(seen?.changed.filter((c) => c.date !== session.date).map((c) => WEEKDAYS[weekdayOf(c.date)]) ?? []);

  $effect(() => {
    let live = true;
    sessionProfile(drawn, library.list).then((p) => { if (live) profile = p; }).catch(() => {});
    return () => { live = false; };
  });
  $effect(() => {
    if (tab !== "move" || !canMove || days) return;
    sessionDays(session.id).then((d) => {
      days = d;
      day ??= d.find((x) => x.best)?.date ?? null;
    }, (e) => (error = String(e)));
  });

  let asked = 0;
  async function pick(m: number) {
    minutes = m;
    error = null;
    const mine = ++asked;
    try {
      const r = await weekPreview({ type: "shorten", id: session.id, minutes: m });
      if (mine === asked) seen = r;
    } catch (e) {
      if (mine === asked) [error, seen, minutes] = [String(e), null, null];
    }
  }
  const step = (dir: 1 | -1) => {
    const m = stepRide(minutes ?? session.durationMin, dir);
    if (m < session.durationMin) void pick(m);
  };

  async function make(change: WeekChange) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await makeChange(change, session.date);
      ondone();
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }
</script>

<div class="change">
  {#if less && canMove}
    <div class="tabs"><Segmented label="What to change" value={tab} onchange={(v) => (picked = v)}
      options={[{ value: "less", label: "Less time" }, { value: "move", label: "Another day" }]} /></div>
  {/if}

  {#if tab === "less" && less}
    <p class="big">{durationText(minutes ?? session.durationMin)}</p>
    <p class="muted">{Math.round(drawn.targetTss)} TSS{#if minutes != null && after}, was {Math.round(session.targetTss)}{/if}.{" "}{mainSetText(profile, settings.ftpW) ?? ""}</p>
    <div class="chart">{#if profile?.segments.length}<WorkoutProfile segments={profile.segments} durationS={profile.durationS} ftpLine />{/if}</div>
    {#if custom}
      <div class="step">
        <button aria-label="Less time" onclick={() => step(-1)}><Icon name="minus" /></button>
        <b>{durationText(minutes ?? session.durationMin)}</b>
        <button aria-label="More time" onclick={() => step(1)}><Icon name="plus" /></button>
      </div>
    {:else}
      <div class="times" role="group" aria-label="Time you have">
        {#each times as t (t)}
          <button class:on={minutes === t} aria-pressed={minutes === t} onclick={() => pick(t)}>{durationText(t)}</button>
        {/each}
        {#if session.durationMin > 45}<button onclick={() => (custom = true)}>Other</button>{/if}
      </div>
    {/if}
    {#if others.length}<p class="muted">{others.join(", ")} would adapt too.</p>{/if}
    <button class="primary go" disabled={busy || minutes == null || !after}
      onclick={() => minutes != null && make({ type: "shorten", id: session.id, minutes })}>
      {minutes == null ? "Pick a time" : `Use ${durationText(minutes)}`}
    </button>
  {:else if canMove}
    <div class="days" role="radiogroup" aria-label="Move to">
      {#each days ?? [] as d (d.date)}
        <button class="day" class:on={day === d.date} role="radio" aria-checked={day === d.date} onclick={() => (day = d.date)}>
          <span class="date">{WEEKDAYS[weekdayOf(d.date)]}<b>{dayNumber(d.date)}</b></span>
          <span class="what"><b>{d.planned.join(", ") || "Free"}</b>{#if d.note}<span>{d.note}</span>{/if}</span>
        </button>
      {/each}
      {#if days && !days.length}<p class="muted">No other day can take it.</p>{/if}
    </div>
    <button class="primary go" disabled={busy || !day} onclick={() => day && make({ type: "move", id: session.id, date: day })}>
      {day ? `Move to ${weekdayName(day)}` : "Pick a day"}
    </button>
  {/if}

  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="more">
    {#if canEase}<button disabled={busy} onclick={() => make({ type: "ease", id: session.id })}><Icon name="ease" size={20} />Easier</button>{/if}
    <button disabled={busy} onclick={() => make({ type: "skip", id: session.id })}><Icon name="skip" size={20} />Skip it</button>
  </div>
</div>

<style>
  .change { display: flex; flex-direction: column; gap: 12px; }
  p { margin: 0; }
  .tabs :global(.seg) { display: flex; gap: 3px; }
  .tabs :global(.seg button) { flex: 1; }
  .big { font-size: 3.2rem; line-height: 1.1; font-weight: 800; letter-spacing: -0.03em; }
  .chart { height: 110px; margin: 4px 0; }
  .times { display: flex; gap: 3px; }
  .times button { flex: 1; min-width: 0; min-height: 48px; padding: 0 4px; border-radius: 8px; white-space: nowrap; }
  .times button:first-child { border-radius: 24px 8px 8px 24px; }
  .times button:last-child { border-radius: 8px 24px 24px 8px; }
  .times button.on { background: var(--primary); color: var(--on-primary); font-weight: 600; border-radius: 24px; }
  .step { display: flex; align-items: center; justify-content: center; gap: 20px; font-size: 1.15rem; }
  .step button { display: grid; place-items: center; width: 56px; height: 56px; padding: 0; border-radius: 50%; }
  .step b { min-width: 6rem; text-align: center; }
  .days { display: grid; gap: 3px; }
  .day { display: flex; align-items: center; gap: 14px; min-height: 60px; padding: 8px 16px; border-radius: 8px; text-align: left; font-weight: 400; }
  .day:first-child { border-top-left-radius: 24px; border-top-right-radius: 24px; }
  .day:last-child { border-bottom-left-radius: 24px; border-bottom-right-radius: 24px; }
  .day.on { background: var(--primary-container); color: var(--on-primary-container); box-shadow: inset 0 0 0 2px var(--primary); }
  .date { flex: none; width: 2.4rem; text-align: center; font-size: 0.8rem; line-height: 1.2; }
  .date b { display: block; font-size: 1.12rem; }
  .what { min-width: 0; }
  .what b { display: block; font-weight: 600; }
  .what span { font-size: 0.88rem; opacity: 0.85; }
  .go { min-height: 56px; border-radius: 28px; font-size: 1.06rem; }
  .more { display: flex; gap: 8px; }
  .more button { flex: 1; display: flex; align-items: center; justify-content: center; gap: 8px; min-height: 48px; background: transparent; border-color: var(--outline); }
</style>
