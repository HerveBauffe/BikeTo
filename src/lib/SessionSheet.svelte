<script lang="ts">
  // One planned session (Calendar, Today) on a bottom sheet: title, role and phase, duration, TSS,
  // the profile and its parts, then the actions Start, Unskip and Delete
  // (manual sessions only). Events are a time and TSS target: no chart and no Ride unless eased.
  // A ride still ahead opens on ChangePanel (less time, another day, easier, skip), its parts folded.
  // The chart is the stored, neutral workout (what Garmin gets, D-46); Start plays its indoor
  // form. Strength (D-63) is a list of exercises
  // done on the watch, each with its moving figure, rated once done. The plan adapts to every action (D-34): the parent reloads on `onchanged`.
  import { libraryWorkout, sessionProfile, type SessionProfile } from "./sessionProfile";
  import { library } from "./stores/library.svelte";
  import { session as ride, startPlannedSession } from "./stores/session.svelte";
  import {
    PHASE_LABELS, ROLE_LABELS, daysBetween, isPlanRace, isTouched, movedFrom, sessionCountRide, sessionDelete, sessionRefuseRide, sessionReset, sessionSkip, sessionUndoEase,
    type ActivityBrief, type Phase, type PlannedSession, type SessionState,
  } from "./plan";
  import { feelLabel } from "./groupRide";
  import { STATUS_LABEL, canRide, durationText, isTargetOnly, kindText } from "./calendarView";
  import { countable, doseLine, isStrength, sessionFeedback, type Feedback } from "./strength";
  import { dayOf } from "./analytics";
  import { dayNumber } from "./calendarView";
  import { longDate } from "./dashboardView";
  import { stepDuration, workoutParts } from "./steps";
  import ChangePanel from "./ChangePanel.svelte";
  import Cog from "./Cog.svelte";
  import Disclosure from "./Disclosure.svelte";
  import ExerciseSheet from "./ExerciseSheet.svelte";
  import Figure from "./Figure.svelte";
  import Icon from "./Icon.svelte";
  import LoadBar from "./LoadBar.svelte";
  import Sheet from "./Sheet.svelte";
  import WorkoutProfile from "./WorkoutProfile.svelte";
  import { go } from "./stores/router.svelte";
  import { settings } from "./stores/settings.svelte";
  import { mainSetLine, targetStats } from "./segmentInfo";

  let { session, sessionState = null, phase = null, rides = [], start = true, onclose, onchanged }: {
    session: PlannedSession;
    sessionState?: SessionState | null;
    phase?: Phase | null;
    /** Rides and strength workouts of this day no session matched: each of the right sport can be counted for this session. */
    rides?: ActivityBrief[];
    /** Offer Start (off when the card behind already does). */
    start?: boolean;
    onclose: () => void;
    /** After Easier, Undo, Skip (the updated session) or Delete (null). */
    onchanged: (s: PlannedSession | null) => void;
  } = $props();

  /** The exercise opened large. */
  let shown = $state<number | null>(null);
  let busy = $state(false);
  let message = $state<string | null>(null);
  let confirmDelete = $state(false);
  let profile = $state<SessionProfile | null>(null);

  const libSummary = $derived(libraryWorkout(session, library.list));
  const status = $derived(sessionState?.status ?? "planned");
  const done = $derived(status === "done");
  const targetOnly = $derived(isTargetOnly(session) && !session.easedFrom);
  const strength = $derived(isStrength(session));
  const moved = $derived(movedFrom(session));
  /** Easier only when it makes the session easier (Rust's `canEase`). */
  const canEase = $derived(sessionState ? sessionState.canEase : session.kind.type !== "event" && session.kind.type !== "groupRide" && !strength);

  const ahead = $derived(daysBetween(dayOf(), session.date));
  /** A ride still ahead can change; a race of the plan only in Races…. */
  const changes = $derived(!done && !strength && !session.skipped && ahead >= 0 && !isPlanRace(session));

  $effect(() => {
    let live = true;
    profile = null;
    sessionProfile(session, library.list).then((p) => { if (live) profile = p; }).catch(() => {});
    return () => { live = false; };
  });

  /** "Today. Key session, build week." */
  const about = $derived.by(() => {
    const what = strength ? "Strength" : session.role === "event" ? kindText(session.kind) : ROLE_LABELS[session.role];
    const week = phase && session.planId ? `, ${PHASE_LABELS[phase].toLowerCase()} week` : "";
    const kind = kindText(session.kind, libSummary?.category);
    return [
      session.date === dayOf() ? "Today" : longDate(session.date),
      `${what}${kind !== what ? `, ${kind.toLowerCase().replace("vo2", "VO2").replace("ftp", "FTP")}` : ""}${session.kind.type === "groupRide" ? `, ${feelLabel(session.kind.feel).toLowerCase()}` : ""}${week}`,
      changes && `${durationText(session.durationMin)}, ${Math.round(session.targetTss)} TSS`,
      moved && `Moved from ${moved}`,
      !session.planId && "Added by hand",
      session.forEvent && `For ${session.forEvent}`,
      status !== "today" && status !== "planned" && STATUS_LABEL[status],
    ].filter(Boolean).join(". ");
  });
  const parts = $derived(!targetOnly && profile ? workoutParts(profile.segments, settings.ftpW) : []);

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

  const doRide = () => run(async () => {
    await startPlannedSession(session.id);
    if (ride.error) message = ride.error;
  });
  const undoEase = () => run(async () => onchanged(await sessionUndoEase(session.id)));
  const notThisRide = () => run(async () => {
    if (sessionState?.activityId) onchanged(await sessionRefuseRide(session.id, sessionState.activityId));
  });
  const countRide = (id: string) => run(async () => onchanged(await sessionCountRide(session.id, id)));
  /** Pressing the current one takes it back. */
  const rate = (f: Feedback) => run(async () => onchanged(await sessionFeedback(session.id, session.feedback === f ? null : f)));
  const skip = () => run(async () => onchanged(await sessionSkip(session.id, !session.skipped)));
  /** Back to the plan, which may move or drop it. */
  const reset = () => run(async () => {
    await sessionReset(session.id);
    onchanged(null);
  });
  function del() {
    if (!confirmDelete) {
      confirmDelete = true;
      return;
    }
    void run(async () => {
      await sessionDelete(session.id);
      onchanged(null);
    });
  }
</script>

  {#snippet partsList()}
      {#if session.kind.type === "strength"}
        <ul class="parts">
          {#each session.kind.exercises as e, i (i)}
            <li class="exercise"><button onclick={() => (shown = i)}>
              <span class="fig"><Figure exercise={e.exercise} /></span>
              <span><b>{e.label}</b><span class="muted">{doseLine(e)}</span></span>
            </button></li>
          {/each}
        </ul>
      {:else if parts.length}
        <ul class="parts">
          {#each parts as p, i (i)}
            <li><i style:background={p.color}></i><b>{p.name}</b><span class="muted">{stepDuration(p.durationS)}</span><span class="power">{p.power}</span></li>
          {/each}
        </ul>
      {:else if targetOnly}
        <p>{session.kind.type === "groupRide" ? "A ride with others. The outdoor ride from your watch on this day counts for it." : "Your event. An imported ride on this day counts for it."}</p>
      {/if}
    
  {/snippet}

<Sheet label={session.title} {onclose}>
  <header>
    <Cog size={60} fill={done ? "var(--primary)" : "var(--primary-container)"}><b class="day" class:done>{dayNumber(session.date)}</b></Cog>
    <div class="title">
      <h2>{session.title}</h2>
      <p class="muted">{about}.</p>
    </div>
    {#if !changes}<dl>
      <div><dt>{targetOnly ? "Target time" : "Duration"}</dt><dd>{durationText(session.durationMin)}</dd></div>
      {#if !strength}<div><dt>{targetOnly ? "Target TSS" : "TSS"}</dt><dd>{Math.round(session.targetTss)}</dd></div>{/if}
    </dl>{/if}
  </header>

  {#if changes}
    <div class="panel">
      {#if start && canRide(session)}<button class="primary start" disabled={busy} onclick={doRide}><Icon name="play" />Start</button>{/if}
      {#key session.id}<ChangePanel {session} inWindow={ahead < 7} canMove canEase={canEase && !session.easedFrom} ondone={() => onchanged(null)} />{/key}
    </div>
  {:else if !targetOnly && !strength && profile?.segments.length}
    <div class="chart"><WorkoutProfile segments={profile.segments} durationS={profile.durationS} ftpLine ftpW={settings.ftpW} /></div>
  {/if}

  <div class="body">
    {#if !changes}<div class="left">{@render partsList()}</div>
    {:else if parts.length}<div class="left"><Disclosure title="Details" summary={`${parts.length} parts`}>{@render partsList()}</Disclosure></div>{/if}

    <div class="right">
      {#if done && sessionState?.doneTss != null}
        <div class="ridden">
          {#if strength || !session.targetTss}<b>{Math.round(sessionState.doneTss)} TSS done</b>{:else}<LoadBar done={sessionState.doneTss} planned={session.targetTss} />{/if}
        </div>
      {/if}
      {#if session.easedFrom}
        <p>Eased from <b>{session.easedFrom.title}</b>, {Math.round(session.easedFrom.targetTss)} TSS.{#if session.autoNote}{" "}{session.autoNote}{/if}</p>
      {/if}
      {#if !done && isTouched(session)}<p class="muted">You changed this session, so the plan leaves it alone. Reset lets the plan decide again.</p>{/if}
      {#if profile && !strength && !targetOnly && !changes}
        {@const line = mainSetLine(profile.mainSet, profile.mainSetPower, settings.ftpW)}
        {@const st = targetStats(profile.segments, settings.ftpW)}
        {#if line}<p class="main">{line.replace(" @ ", " at ").replace(" · ", ", ")}</p>{/if}
        {#if st}<p class="muted">Average {st.avgW} W, highest {st.peakW} W.</p>{/if}
      {/if}
      {#if strength}
        {#if done}
          <div role="group" aria-label="How was it?">
            <p class="muted">How was it?{#if session.feedback}{" "}Your next sessions follow.{/if}</p>
            <div class="group">
              <button aria-pressed={session.feedback === "tooHard"} class:on={session.feedback === "tooHard"} disabled={busy} onclick={() => rate("tooHard")}>Too hard</button>
              <button aria-pressed={session.feedback === "tooEasy"} class:on={session.feedback === "tooEasy"} disabled={busy} onclick={() => rate("tooEasy")}>Too easy</button>
            </div>
          </div>
        {:else}
          <p class="muted">Do it with your Garmin watch. The recording marks it done.</p>
        {/if}
        <button onclick={() => { onclose(); go("strength"); }}>Equipment and progress</button>
      {/if}

      <div class="actions">
        {#if message}<p class="error" role="alert">{message}</p>{/if}
        {#if !changes && canRide(session)}<button class="primary start" disabled={busy} onclick={doRide}><Icon name="play" />{done ? "Ride it again" : "Start"}</button>{/if}
        {#if done && sessionState?.activityId}
          <button disabled={busy} onclick={notThisRide}>{strength ? "Not this workout" : "Not this ride"}</button>
        {/if}
        {#if !done}
          {#each countable(session, rides) as r (r.id)}
            <button disabled={busy} onclick={() => countRide(r.id)}>{strength ? "Count this workout" : "Count this ride"}: {r.name}, {durationText(Math.round(r.movingS / 60))}</button>
          {/each}
          <div class="group">
            {#if session.easedFrom}
              <button disabled={busy} onclick={undoEase}>Undo easier</button>
            {/if}
            {#if isTouched(session)}<button disabled={busy} onclick={reset}>Reset</button>{/if}
            {#if !changes}<button disabled={busy} onclick={skip}><Icon name="skip" size={20} />{session.skipped ? "Unskip" : "Skip"}</button>{/if}
          </div>
        {/if}
        {#if !done && isPlanRace(session)}<button onclick={() => go("calendar", false, "races")}>Change it in Races…</button>{/if}
        {#if !session.planId}
          <button class="danger" disabled={busy} onclick={del} onblur={() => (confirmDelete = false)}>{confirmDelete ? "Press again to delete" : "Delete"}</button>
        {/if}
      </div>
    </div>
  </div>
</Sheet>
{#if session.kind.type === "strength" && shown != null}
  <ExerciseSheet exercises={session.kind.exercises} bind:index={shown} onclose={() => (shown = null)} />
{/if}

<style>
  header { display: flex; align-items: center; gap: 20px; flex-wrap: wrap; }
  .day { font-size: 1.25rem; color: var(--on-primary-container); }
  .day.done { color: var(--on-primary); }
  .title { flex: 1; min-width: 220px; }
  h2 { margin: 0; font-size: clamp(1.45rem, 5.5vw, 1.88rem); line-height: 1.25; font-weight: 700; letter-spacing: -0.01em; overflow-wrap: anywhere; }
  p { margin: 0; }
  dl { display: flex; gap: 36px; margin: 0; }
  dt { color: var(--muted); }
  dd { margin: 0; font-size: 1.88rem; line-height: 1.25; font-weight: 700; white-space: nowrap; }
  .chart { height: clamp(96px, 19vh, 150px); margin-top: 24px; }
  .body { display: flex; gap: 24px 40px; margin-top: 24px; }
  .left { flex: 1.25; min-width: 0; }
  .left:not(:has(*)) { display: none; }
  .right { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 10px; }
  .main { font-size: 1.12rem; font-weight: 600; }
  .ridden { padding: 14px 18px; border-radius: 20px; background: var(--primary-container); color: var(--on-primary-container); }
  .parts { display: flex; flex-direction: column; gap: 3px; margin: 0; padding: 0; list-style: none; }
  .parts li { display: flex; align-items: center; gap: 14px; min-height: 26px; padding: 11px 18px; border-radius: 6px; background: var(--mid); }
  .parts li:first-child { border-top-left-radius: 20px; border-top-right-radius: 20px; }
  .parts li:last-child { border-bottom-left-radius: 20px; border-bottom-right-radius: 20px; }
  .parts li.exercise { padding: 0; }
  .exercise button { display: flex; align-items: center; gap: 16px; width: 100%; padding: 8px 18px 8px 10px; border-radius: inherit; background: transparent; text-align: left; font-weight: 400; }
  .exercise button > span:last-child { display: flex; flex-direction: column; min-width: 0; }
  .fig { flex: none; width: 84px; height: 72px; }
  .parts i { flex: none; width: 8px; height: 26px; border-radius: 4px; filter: var(--zone-filter); }
  .parts li:not(.exercise) b { flex: 1; min-width: 0; }
  .parts b { font-weight: 600; }
  .power { min-width: 6.5rem; text-align: right; font-weight: 600; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .panel { display: flex; flex-direction: column; gap: 16px; margin-top: 20px; }
  .panel > .start { display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 56px; border-radius: 28px; }
  .actions { display: flex; flex-direction: column; gap: 10px; margin-top: auto; padding-top: 14px; }
  .actions button, .group button { display: flex; align-items: center; justify-content: center; gap: 10px; min-height: 56px; padding: 6px 12px; font-weight: 600; background: var(--secondary-container); color: var(--on-secondary-container); }
  .actions > button { border-radius: 28px; }
  .actions .start { min-height: 64px; border-radius: 32px; font-size: 1.18rem; background: var(--primary); color: var(--on-primary); }
  .actions .danger { background: transparent; color: var(--bad); }
  .group { display: flex; gap: 3px; margin-top: 6px; }
  .actions .group { margin-top: 0; }
  .group button { flex: 1 1 0; border-radius: 8px; }
  .group button:first-child { border-top-left-radius: 28px; border-bottom-left-radius: 28px; }
  .group button:last-child { border-top-right-radius: 28px; border-bottom-right-radius: 28px; }
  .group button.on { background: var(--primary); color: var(--on-primary); }
  @media (max-width: 760px) { header { gap: 14px; } .body { flex-direction: column; } dl { gap: 24px; } }
</style>
