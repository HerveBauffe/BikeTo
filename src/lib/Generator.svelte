<script module lang="ts">
  // The generator's choices and last options outlive the component (switching modes and
  // reopening the editor keep them).
  import type { GenCard, GenRequest, WorkoutKind } from "./editor";

  const gen = $state({
    kind: "auto" as WorkoutKind | "auto",
    durationMin: 60,
    intensity: 3,
    targetTss: null as number | null,
    /** The request behind `options` (kind resolved), used for swaps. */
    request: null as GenRequest | null,
    options: [] as GenCard[],
    swaps: [0, 0, 0],
    /** The training-profile setup was skipped (for this session). */
    skipped: false,
  });
</script>

<script lang="ts">
  // Generate mode of the workout editor: training type, length, intensity and an optional
  // TSS target → three option cards, each with "Swap", "Use this" and "Save". Our own flow
  // and code (the generator is velo-core::generator, D-05).
  // Before the first use, a 4-step setup asks for the training profile (D-32: time and
  // experience, goal, rider type and weak spots, cadence drills); then a summary line with Edit.
  import Segmented from "./Segmented.svelte";
  import Stepper from "./Stepper.svelte";
  import TrainingFields from "./TrainingFields.svelte";
  import WorkoutProfile from "./WorkoutProfile.svelte";
  import { settings, saveTraining } from "./stores/settings.svelte";
  import { nextStep, prevStep, profileSummary, stepProblem, WIZARD_STEPS, type TrainingProfile } from "./training";
  import { generate, generateSwap, kindLabel, WORKOUT_KINDS } from "./editor";
  import { powerMax } from "./chart";
  import { minutes } from "./format";
  import { clamp, stepGrid } from "./editorModel";

  let { onuse, onsave, saving = false }: {
    onuse: (c: GenCard) => void;
    onsave: (c: GenCard) => void;
    saving?: boolean;
  } = $props();

  const INTENSITIES = [
    { value: 1, label: "1" },
    { value: 2, label: "2" },
    { value: 3, label: "3" },
    { value: 4, label: "4" },
    { value: 5, label: "5" },
  ];

  let busy = $state(false);
  let error = $state<string | null>(null);

  // ---- training-profile setup ----
  const INTROS = [
    "A few questions so generated workouts fit you. You can change the answers any time in Settings.",
    "What are you training for? \"Pick for me\" and the interval choice follow it.",
    "Where are you strong, and what would you like to improve? Weak spots get more work.",
    "Short high-cadence spin-ups in easy rides improve pedalling. Low-cadence work only comes with a climbing or gravel goal, or the weak spot.",
  ];
  let editing = $state(false);
  let step = $state(0);
  let draft = $state<TrainingProfile>({ ...settings.training });
  let stepNote = $state<string | null>(null);
  const showWizard = $derived(editing || (settings.loaded && !settings.trainingSet && !gen.skipped));

  function openWizard() {
    draft = { ...$state.snapshot(settings.training), weakSpots: [...settings.training.weakSpots] };
    step = 0;
    stepNote = null;
    editing = true;
  }

  function closeWizard() {
    editing = false;
  }

  async function wizNext() {
    const n = nextStep(step, draft);
    stepNote = stepProblem(step, draft);
    if (n === "done") {
      try {
        await saveTraining($state.snapshot(draft) as TrainingProfile);
        closeWizard();
      } catch (e) {
        stepNote = `Not saved: ${e}`;
      }
      return;
    }
    if (n !== step) {
      step = n;
    }
  }

  function wizBack() {
    stepNote = null;
    if (step === 0) {
      if (editing) closeWizard();
      else {
        gen.skipped = true;
      }
      return;
    }
    step = prevStep(step);
  }

  const fixedMax = $derived(Math.max(1.2, ...gen.options.map((o) => powerMax(o.preview.segments))));

  async function run() {
    if (busy) return;
    busy = true;
    error = null;
    const req: GenRequest = {
      kind: gen.kind,
      durationMin: gen.durationMin,
      intensity: gen.intensity,
      targetTss: gen.targetTss,
      seed: Math.floor(Math.random() * 2 ** 32),
    };
    try {
      const r = await generate(req);
      gen.request = { ...req, kind: r.kind };
      gen.options = r.options;
      gen.swaps = [0, 0, 0];
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  async function swap(i: number) {
    if (busy || !gen.request) return;
    busy = true;
    error = null;
    try {
      const n = gen.swaps[i] + 1;
      const c = await generateSwap(gen.request, $state.snapshot(gen.options) as GenCard[], i, n);
      gen.swaps[i] = n;
      gen.options[i] = c;
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  function stepTss(d: 1 | -1) {
    const t = gen.targetTss;
    if (t == null) gen.targetTss = d > 0 ? 40 : null;
    else if (d < 0 && t <= 10) gen.targetTss = null;
    else gen.targetTss = stepGrid(t, d, 5, 10, 400);
  }
</script>

<div class="gen">
  {#if showWizard}
    <section class="card wizard" aria-label="Training profile">
      <div class="bars" role="img" aria-label={`Step ${step + 1} of ${WIZARD_STEPS.length}`}>{#each WIZARD_STEPS as w, i (w.id)}<i class:on={i <= step}></i>{/each}</div>
      <h2>{WIZARD_STEPS[step].title}</h2>
      <p class="muted">{INTROS[step]}</p>
      <TrainingFields value={draft} onchange={(p) => { draft = p; stepNote = null; }} parts={[WIZARD_STEPS[step].id]} />
      {#if stepNote}<p class="error">{stepNote}</p>{/if}
      <div class="wz-bar">
        <button onclick={wizBack}>{step > 0 ? "Back" : editing ? "Cancel" : "Skip for now"}</button>
        <button class="primary" onclick={wizNext}>{step + 1 === WIZARD_STEPS.length ? "Save profile" : "Next"}</button>
      </div>
    </section>
  {:else}
    <div class="chips" role="group" aria-label="Training type">
      <button class:on={gen.kind === "auto"} aria-pressed={gen.kind === "auto"} onclick={() => (gen.kind = "auto")}>Pick for me</button>
      {#each WORKOUT_KINDS as k (k.id)}
        <button class:on={gen.kind === k.id} aria-pressed={gen.kind === k.id} onclick={() => (gen.kind = k.id)}>{k.label}</button>
      {/each}
    </div>

    <section class="card knobs" aria-label="Options">
      <Stepper label="Length" value={gen.durationMin} width="5rem"
        format={(v) => minutes(v * 60)}
        parse={(t) => { const n = parseInt(t, 10); return Number.isFinite(n) ? n : null; }}
        onstep={(d) => (gen.durationMin = stepGrid(gen.durationMin, d, 15, 30, 180))}
        onset={(v) => (gen.durationMin = clamp(Math.round(v / 15) * 15, 30, 180))} />
      <div class="intensity">
        <span>Intensity, 1 easy to 5 hard</span>
        <Segmented label="Intensity" options={INTENSITIES} value={gen.intensity} onchange={(v) => (gen.intensity = v)} />
      </div>
      <Stepper label="TSS" value={gen.targetTss ?? 0} width="3.6rem"
        format={(v) => (v ? String(v) : "Any")}
        parse={(t) => { const n = parseInt(t, 10); return Number.isFinite(n) ? n : /^(any)?$/i.test(t.trim()) ? 0 : null; }}
        onstep={stepTss}
        onset={(v) => (gen.targetTss = v > 0 ? clamp(Math.round(v), 10, 400) : null)} />
      <button class="primary go" disabled={busy} onclick={run}>{gen.options.length ? "Generate again" : "Generate"}</button>
    </section>

    {#if settings.loaded}
      <p class="muted profile-line">
        {settings.trainingSet ? "Fitted to your profile" : "No training profile yet, using the defaults"}: {profileSummary(settings.training)}
        <button class="link" onclick={openWizard}>{settings.trainingSet ? "Change" : "Set up"}</button>
      </p>
    {/if}
    {#if error}<p class="error">{error}</p>{/if}

    {#if gen.options.length && gen.request}
      {#if gen.kind === "auto"}<p class="muted">Picked for you: {kindLabel(gen.request.kind as WorkoutKind).toLowerCase()}</p>{/if}
      <div class="cards">
        {#each gen.options as o, i (i)}
          <article class="card opt">
            <h2>{o.workout.name}</h2>
            <div class="profile"><WorkoutProfile segments={o.preview.segments} durationS={o.preview.durationS} {fixedMax} ftpLine /></div>
            <p class="stats"><b>{minutes(o.preview.durationS)}</b><span><b>{Math.round(o.preview.tss)}</b> TSS</span><span><b>{o.preview.if.toFixed(2)}</b> IF</span></p>
            {#if gen.request.targetTss && !o.targetMet}<p class="miss">More than 10 % off {gen.request.targetTss} TSS</p>{/if}
            {#if o.why}<p>{o.why}</p>{/if}
            {#if o.workout.description}<p class="desc muted">{o.workout.description}</p>{/if}
            <div class="acts">
              <button class="primary use" onclick={() => onuse(o)}>Use this</button>
              <button disabled={busy} onclick={() => swap(i)}>Swap</button>
              <button disabled={saving} onclick={() => onsave(o)}>Save</button>
            </div>
          </article>
        {/each}
      </div>
    {:else}
      <p class="muted">Choose a type, a length and an intensity, then generate. You get three workouts to pick from.</p>
    {/if}
  {/if}
</div>

<style>
  .gen { display: flex; flex-direction: column; gap: 14px; }
  p { margin: 0; }
  h2 { margin: 0; font-size: 1.12rem; }
  .wizard { display: flex; flex-direction: column; gap: 12px; max-width: 900px; }
  .wizard h2 { font-size: 1.4rem; }
  .bars { display: flex; gap: 4px; margin-bottom: 8px; }
  .bars i { flex: 1; height: 8px; border-radius: 4px; background: var(--highest); }
  .bars i.on { background: var(--primary); }
  .wz-bar { display: flex; justify-content: space-between; gap: 16px; }
  .wz-bar button { min-height: 52px; padding: 0 30px; border-radius: 26px; }
  .chips { display: flex; flex-wrap: wrap; gap: 8px; }
  .chips button { min-height: 48px; background: transparent; border-color: var(--outline); }
  .chips button.on { background: var(--primary); color: var(--on-primary); border-color: transparent; font-weight: 600; }
  .knobs { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 14px 36px; padding-block: 16px; }
  .intensity { display: flex; flex-direction: column; gap: 4px; }
  .intensity > span { color: var(--muted); font-size: 0.9rem; }
  .intensity :global(.seg button) { min-width: 44px; min-height: 44px; padding: 0 12px; }
  .go { min-height: 56px; margin-left: auto; padding: 0 28px; border-radius: 28px; }
  .link { min-height: 44px; padding: 0 8px; background: transparent; color: var(--primary); font-weight: 600; }
  .cards { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
  .opt { display: flex; flex-direction: column; gap: 10px; }
  .profile { height: 104px; }
  .stats { display: flex; flex-wrap: wrap; gap: 4px 18px; color: var(--muted); font-variant-numeric: tabular-nums; }
  .stats b { color: var(--text); font-size: 1.3rem; }
  .miss { color: var(--warn); }
  .desc { font-size: 0.92rem; display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  .acts { display: grid; grid-template-columns: 1fr 1fr; gap: 6px 3px; margin-top: auto; padding-top: 6px; }
  .acts button { min-height: 48px; font-weight: 600; background: var(--secondary-container); color: var(--on-secondary-container); }
  .acts .use { grid-column: 1 / -1; min-height: 52px; border-radius: 26px; background: var(--primary); color: var(--on-primary); }
  .acts button:nth-child(2) { border-radius: 24px 8px 8px 24px; }
  .acts button:nth-child(3) { border-radius: 8px 24px 24px 8px; }
  @media (max-width: 900px) { .cards { grid-template-columns: minmax(0, 1fr); } }
</style>
