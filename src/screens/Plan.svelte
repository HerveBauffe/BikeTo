<script lang="ts">
  // Plan wizard (D-34, D-35): goal; length, start, races and FTP tests; the usual week; style and a
  // look at the weeks, then Create. The plan is computed in Rust (`plan_preview`, `plan_create`);
  // this screen only asks.
  import { onMount } from "svelte";
  import Dialog from "../lib/Dialog.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import RideNow from "../lib/RideNow.svelte";
  import Tiles, { type Tile } from "../lib/Tiles.svelte";
  import PlanRaces from "../lib/PlanRaces.svelte";
  import PlanGoalCard from "../lib/PlanGoalCard.svelte";
  import RestDaysControl from "../lib/RestDaysControl.svelte";
  import PlanPreview from "../lib/PlanPreview.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Stepper from "../lib/Stepper.svelte";
  import Toggle from "../lib/Toggle.svelte";
  import WizardDate from "../lib/WizardDate.svelte";
  import WizardWeekGrid from "../lib/WizardWeekGrid.svelte";
  import { dayOf, shiftDay } from "../lib/analytics";
  import { ZONES } from "../lib/chart";
  import {
    planContext, planCreate, planGoalFocus, planPreview, type GoalFocus, type PlanContext, type PlanDraft, type PlanStyle,
  } from "../lib/plan";
  import {
    PLAN_STEPS, WEEKS_MAX, WEEKS_MIN, buildRequest, dayLabel, defaultCurrentHours, defaultGrid, eventWeeks, gridProblem, hm,
    lengthProblem, newRace, newSeed, planTotals, racesLength, racesProblem, stepWeeks, type WizardState,
  } from "../lib/planWizard";
  import { back, go } from "../lib/stores/router.svelte";
  import { settings } from "../lib/stores/settings.svelte";
  import { GOALS, profileOf, type TrainingProfile } from "../lib/training";

  const STYLES: { value: PlanStyle; label: string }[] = [
    { value: "polarized", label: "Polarized" },
    { value: "sweetSpot", label: "Sweet spot" },
  ];
  const STYLE_HINTS: Record<PlanStyle, string> = {
    polarized: "Mostly easy endurance with a few hard VO2max-type sessions. Time-efficient at higher volumes.",
    sweetSpot: "More time just under threshold. Gets a lot out of few hours, but feels harder day to day.",
  };
  const QUESTIONS = [
    ["What are you training for?", "The bars show how each goal shares out the harder riding. Most riding stays easy."],
    ["How long, and from when?", "With races, the plan runs to the last one and has you fresh for each."],
    ["When can you ride?", "The days and the time you have. The plan rests on some of them. Indoors or out is up to you on the day."],
    ["Check your plan", "Pick a style and see the weeks change."],
  ];

  const today = dayOf();
  let step = $state(0);
  let ctx = $state<PlanContext | null>(null);
  let profile = $state<TrainingProfile>({ ...settings.training });
  let ready = $state(false);
  let loadError = $state<string | null>(null);
  let w = $state<WizardState>({
    goal: settings.training.goal,
    start: shiftDay(today, 1),
    lengthKind: "weeks",
    weeks: 8,
    races: [newRace([], shiftDay(today, 1 + 12 * 7 - 1))],
    ftpTests: true,
    grid: defaultGrid(settings.training.weeklyHours),
    style: "polarized",
    seed: newSeed(),
    currentHours: defaultCurrentHours(null, settings.training.weeklyHours),
    restDays: null,
  });
  /** Goal cards' intensity focus per style (`plan_goal_focus`). */
  let focus = $state<Partial<Record<PlanStyle, GoalFocus[]>>>({});
  let note = $state<string | null>(null);

  let draft = $state<PlanDraft | null>(null);
  let previewError = $state<string | null>(null);
  let previewing = $state(false);
  let creating = $state(false);
  let createError = $state<string | null>(null);
  let confirming = $state(false);

  const focusOf = (g: string) => focus[w.style]?.find((f) => f.goal === g) ?? null;
  $effect(() => {
    const st = w.style;
    if (focus[st]) return;
    planGoalFocus(st).then((f) => (focus[st] = f)).catch(() => {});
  });
  const lengthNote = $derived(
    w.lengthKind === "weeks"
      ? lengthProblem(w.start, today, { kind: "weeks", weeks: w.weeks })
      : racesProblem(w.races) ?? (w.races.some((r) => r.date < w.start) ? "A race is before the plan starts" : lengthProblem(w.start, today, racesLength(w.races))),
  );
  const raceEnd = $derived(racesLength(w.races));
  const evWeeks = $derived(raceEnd.kind === "event" && raceEnd.date ? eventWeeks(w.start, raceEnd.date) : 0);
  const last = PLAN_STEPS.length - 1;
  onMount(() => {
    planContext()
      .then((c) => {
        ctx = c;
        if (c.profile) {
          profile = profileOf(c.profile);
          w.goal = profile.goal;
          w.grid = defaultGrid(profile.weeklyHours);
        }
        w.currentHours = defaultCurrentHours(c.currentWeeklyHours, profile.weeklyHours);
      })
      .catch((e) => (loadError = String(e)))
      .finally(() => {
        ready = true;
      });
  });


  function problem(s: number): string | null {
    if (s === 1) return lengthNote;
    if (s === 2) return gridProblem(w.grid);
    return null;
  }

  function next() {
    note = problem(step);
    if (note) return;
    if (step < last) {
      step += 1;
    }
  }

  function prev() {
    note = null;
    createError = null;
    if (step === 0) {
      if (!back()) go("calendar", true);
      return;
    }
    step -= 1;
  }

  // Preview on the last step, debounced; stale answers are dropped.
  let seq = 0;
  $effect(() => {
    if (step !== last) return;
    const req = buildRequest($state.snapshot(w) as WizardState);
    const id = ++seq;
    previewing = true;
    const t = setTimeout(async () => {
      try {
        const d = await planPreview(req);
        if (id === seq) {
          draft = d;
          previewError = null;
        }
      } catch (e) {
        if (id === seq) {
          draft = null;
          previewError = String(e);
        }
      }
      if (id === seq) previewing = false;
    }, 300);
    return () => clearTimeout(t);
  });

  async function create() {
    if (creating) return;
    if (ctx?.activePlan && !confirming) {
      openConfirm();
      return;
    }
    closeConfirm();
    creating = true;
    createError = null;
    try {
      await planCreate(buildRequest($state.snapshot(w) as WizardState));
      go("calendar", true);
    } catch (e) {
      createError = `The plan was not created: ${e}`;
    }
    creating = false;
  }

  const tiles = $derived.by((): Tile[] => {
    if (!draft) return [];
    const t = planTotals(draft.weeks);
    const races = w.lengthKind === "event" ? w.races : [];
    return [
      { label: "Average week", value: String(Math.round(t.avgTss)), unit: "TSS" },
      { label: "Time a week", value: hm(t.avgMin) },
      { label: "You ride now", value: hm(w.currentHours * 60), unit: "a week",
        sub: ctx?.currentWeeklyTss != null ? `${Math.round(ctx.currentWeeklyTss)} TSS a week in BikeTo, fitness ${Math.round(ctx.ctl)}` : null },
      ...(races.length ? [{ label: races.length === 1 ? "Race" : "Races", value: String(races.length), sub: `last on ${dayLabel(races.map((r) => r.date).sort().at(-1)!)}` }] : []),
    ];
  });

  const openConfirm = () => (confirming = true);
  const closeConfirm = () => (confirming = false);
</script>

<PageHead title="New training plan" sub={ctx?.activePlan ? `Replaces ${ctx.activePlan.name}` : ""} back="Back to the calendar" onback={() => { if (!back()) go("calendar", true); }} />

{#if !ready}
  <p class="muted">Loading…</p>
{:else}
  <ol class="steps" aria-label="Steps">
    {#each PLAN_STEPS as s, i (s.id)}<li class:on={i <= step} aria-current={i === step ? "step" : undefined}>{s.title}</li>{/each}
  </ol>
  {#if loadError}<p class="error">Couldn't read your recent training ({loadError}), so your profile is used.</p>{/if}
  <h2>{QUESTIONS[step][0]}</h2>
  <p class="muted intro">{QUESTIONS[step][1]}</p>

  <div class="body">
    {#if step === 0}
      <div class="goals" role="radiogroup" aria-label="Goal">
        {#each GOALS as g (g.value)}
          <PlanGoalCard label={g.label} hint={g.hint} focus={focusOf(g.value)} selected={w.goal === g.value} onpick={() => (w.goal = g.value)} />
        {/each}
      </div>
      <div class="key">{#each ZONES.slice(2) as z (z.name)}<span><i style:background={z.color}></i>{z.label}</span>{/each}</div>
    {:else if step === 1}
      <Segmented label="Plan length" options={[{ value: "weeks", label: "Number of weeks" }, { value: "event", label: "For races" }]}
        value={w.lengthKind} onchange={(v) => { w.lengthKind = v as "weeks" | "event"; note = null; }} />
      <div class="card fields">
        <WizardDate label="Start" value={w.start} min={today} onchange={(d) => { w.start = d; note = null; }} hint={w.start === shiftDay(today, 1) ? "Tomorrow" : ""} />
        {#if w.lengthKind === "weeks"}
          <Stepper label="Weeks" value={w.weeks} width="3rem" hint={`${WEEKS_MIN} to ${WEEKS_MAX}, ends ${dayLabel(shiftDay(w.start, w.weeks * 7 - 1))}`}
            parse={(t) => { const n = parseInt(t, 10); return Number.isFinite(n) ? n : null; }}
            onstep={(d) => { w.weeks = stepWeeks(w.weeks, d); note = null; }}
            onset={(v) => { w.weeks = Math.min(WEEKS_MAX, Math.max(WEEKS_MIN, Math.round(v))); note = null; }} />
        {:else if evWeeks > 0}
          <p class="long"><b>{evWeeks}</b> {evWeeks === 1 ? "week" : "weeks"}, to the last race</p>
        {/if}
      </div>
      {#if w.lengthKind === "event"}<PlanRaces races={w.races} min={w.start} onchange={(r) => { w.races = r; note = null; }} />{/if}
      <div class="card ftp">
        <Toggle label="FTP tests" hint="A ramp test in week 1 and in the last weeks, to keep your zones right" checked={w.ftpTests} onchange={(v) => (w.ftpTests = v)} />
      </div>
    {:else if step === 2}
      <div class="cols">
        <WizardWeekGrid grid={w.grid} onchange={(g) => { w.grid = g; note = null; }} />
        <div class="side">
          <RideNow grid={w.grid} hours={w.currentHours} appHours={ctx?.currentWeeklyHours ?? null} onchange={(h) => (w.currentHours = h)} />
          <RestDaysControl request={buildRequest($state.snapshot(w) as WizardState)} value={w.restDays} onchange={(v) => (w.restDays = v)} />
        </div>
      </div>
    {:else}
      <div class="style">
        <Segmented label="Plan style" options={STYLES} value={w.style} onchange={(v) => (w.style = v)} />
        <p class="muted">{STYLE_HINTS[w.style]}</p>
      </div>
      <div class="preview" class:stale={previewing} aria-busy={previewing}>
        {#if previewError}
          <p class="error">{previewError}</p>
        {:else if draft}
          <PlanPreview title={`${draft.name}, ${draft.weeks.length} weeks`} weeks={draft.weeks} />
          <Tiles label="Totals" items={tiles} />
          {#each draft.warnings as wn, i (i)}<p class="warning">{wn}</p>{/each}
        {:else}
          <p class="muted">Working out the plan…</p>
        {/if}
      </div>
      {#if createError}<p class="error">{createError}</p>{/if}
    {/if}
  </div>

  {#if note}<p class="error" role="alert">{note}</p>{/if}
  <div class="foot">
    <button onclick={prev}>{step > 0 ? "Back" : "Cancel"}</button>
    {#if step < last}
      <button class="primary" onclick={next}>Next</button>
    {:else}
      <button class="primary" disabled={creating || !draft || !!previewError || previewing} onclick={create}>{creating ? "Creating…" : "Create plan"}</button>
    {/if}
  </div>
{/if}

{#if confirming}
  <Dialog title="Replace your current plan?" keep="Keep my plan" confirm="Replace plan" onclose={closeConfirm} onconfirm={create}>
    <p>{ctx?.activePlan?.name} and all its sessions are deleted. Your rides stay.</p>
  </Dialog>
{/if}

<style>
  .steps { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 4px; margin: 0 0 24px; padding: 0; list-style: none; color: var(--muted); font-size: 0.94rem; }
  .steps li::before { content: ""; display: block; height: 8px; margin-bottom: 8px; border-radius: 4px; background: var(--highest); }
  .steps li.on::before { background: var(--primary); }
  .steps li[aria-current] { color: var(--text); font-weight: 600; }
  h2 { margin: 0; font-size: 1.62rem; font-weight: 700; }
  .intro { margin: 4px 0 16px; }
  .body { display: flex; flex-direction: column; align-items: flex-start; gap: 14px; }
  .body > :global(*) { max-width: 100%; }
  .goals { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 10px; width: 100%; }
  .key { display: flex; flex-wrap: wrap; gap: 6px 20px; font-size: 0.94rem; }
  .key span { display: inline-flex; align-items: center; gap: 7px; }
  .key i { width: 11px; height: 11px; border-radius: 6px; filter: var(--zone-filter); }
  .fields { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 16px 48px; }
  .long { margin: 0; align-self: center; color: var(--muted); }
  .long b { color: var(--text); font-size: 1.8rem; }
  .ftp { width: 100%; max-width: 44rem; box-sizing: border-box; padding: 8px 18px; }
  .cols { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 16px; width: 100%; align-items: start; }
  .side { display: flex; flex-direction: column; gap: 12px; }
  .style { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 20px; }
  .style p { flex: 1 1 20rem; margin: 0; }
  .preview { display: flex; flex-direction: column; gap: 12px; width: 100%; transition: opacity 0.15s; }
  .preview.stale { opacity: 0.6; }
  .preview p { margin: 0; }
  .warning { color: var(--warn); }
  .foot { position: sticky; z-index: 3; bottom: var(--nav-h); display: flex; justify-content: space-between; gap: 16px; margin-top: 12px; padding: 14px 0; background: linear-gradient(transparent, var(--bg) 14px); }
  .foot button { min-height: 56px; padding: 0 32px; border-radius: 28px; font-weight: 600; }
  .foot button:not(.primary) { background: var(--secondary-container); color: var(--on-secondary-container); }
  @media (max-width: 860px) { .cols { grid-template-columns: minmax(0, 1fr); } }
</style>
