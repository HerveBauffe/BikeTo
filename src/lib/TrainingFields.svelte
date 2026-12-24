<script lang="ts">
  // Training profile pickers (D-32), shared by Settings (all parts) and the generator's setup
  // steps (one part per step). The parent owns the value and stores it.
  import Segmented from "./Segmented.svelte";
  import Toggle from "./Toggle.svelte";
  import { equipmentText } from "./equipment";
  import { go } from "./stores/router.svelte";
  import {
    clampHours, EXPERIENCES, GOALS, HOURS_MAX, HOURS_MIN, MAX_WEAK_SPOTS, RIDER_TYPES, toggleWeakSpot, WEAK_SPOTS,
    type TrainingProfile, type WizardStepId,
  } from "./training";

  let {
    value,
    onchange,
    parts = ["time", "goal", "rider", "drills", "strength"],
  }: { value: TrainingProfile; onchange: (p: TrainingProfile) => void; parts?: (WizardStepId | "strength")[] } = $props();

  let hours = $state<number | null>(null);
  $effect.pre(() => {
    hours = value.weeklyHours;
  });
  let full = $state(false);

  const set = (patch: Partial<TrainingProfile>) => onchange({ ...value, ...patch });

  function commitHours() {
    const h = clampHours(typeof hours === "number" ? hours : value.weeklyHours);
    hours = h;
    if (h !== value.weeklyHours) set({ weeklyHours: h });
  }

  function toggleSpot(w: TrainingProfile["weakSpots"][number]) {
    const next = toggleWeakSpot(value.weakSpots, w);
    full = next === value.weakSpots && !value.weakSpots.includes(w);
    if (!full) set({ weakSpots: next });
  }
</script>

<div class="tf">
  {#if parts.includes("time")}
    <label class="field">
      <span class="name">Riding time per week<small class="muted">Hours you can usually train, {HOURS_MIN}–{HOURS_MAX} h</small></span>
      <span class="ctl"><input type="number" min={HOURS_MIN} max={HOURS_MAX} step="0.5" bind:value={hours} onchange={commitHours} /><span class="unit">h</span></span>
    </label>
    <div class="field">
      <span class="name">Structured training<small class="muted">How long you have followed workouts or a plan</small></span>
      <Segmented label="Structured training experience" options={EXPERIENCES} value={value.experience} onchange={(v) => set({ experience: v })} />
    </div>
  {/if}

  {#if parts.includes("goal")}
    <div class="block">
      <span class="name">Goal<small class="muted">What your training is for</small></span>
      <div class="grid" role="radiogroup" aria-label="Goal">
        {#each GOALS as g (g.value)}
          <button class="chip" role="radio" aria-checked={value.goal === g.value} class:on={value.goal === g.value} onclick={() => set({ goal: g.value })}>
            <b>{g.label}</b><small>{g.hint}</small>
          </button>
        {/each}
      </div>
    </div>
  {/if}

  {#if parts.includes("rider")}
    <div class="block">
      <span class="name">Rider type<small class="muted">Where you are already strong</small></span>
      <div class="grid" role="radiogroup" aria-label="Rider type">
        {#each RIDER_TYPES as r (r.value)}
          <button class="chip" role="radio" aria-checked={value.riderType === r.value} class:on={value.riderType === r.value} onclick={() => set({ riderType: r.value })}>
            <b>{r.label}</b><small>{r.hint}</small>
          </button>
        {/each}
      </div>
    </div>
    <div class="block">
      <span class="name">
        Weak spots to work on
        <small class="muted" class:warn={full}>
          {full ? `Up to ${MAX_WEAK_SPOTS}: remove one first` : `Optional, up to ${MAX_WEAK_SPOTS}. ${value.weakSpots.length} chosen`}
        </small>
      </span>
      <div class="grid">
        {#each WEAK_SPOTS as w (w.value)}
          <button class="chip" aria-pressed={value.weakSpots.includes(w.value)} class:on={value.weakSpots.includes(w.value)} onclick={() => toggleSpot(w.value)}>
            <b>{w.label}</b><small>{w.hint}</small>
          </button>
        {/each}
      </div>
    </div>
  {/if}

  {#if parts.includes("drills")}
    <div class="toggle-row">
      <Toggle label="Drills in some easy rides" hint="Some get 1-min spin-ups at 100–110 rpm, some low-cadence force work, most get none" checked={value.cadenceDrills} onchange={(v) => set({ cadenceDrills: v })} />
    </div>
  {/if}

  {#if parts.includes("strength")}
    <div class="toggle-row">
      <Toggle label="Strength sessions in the plan" hint="Legs and core around your rides, sent to your Garmin watch" checked={value.strength} onchange={(v) => set({ strength: v })} />
    </div>
    {#if value.strength}
      <div class="field">
        <span class="name">Equipment and progress<small class="muted">{equipmentText(value.equipment)}</small></span>
        <button onclick={() => go("strength")}>{value.equipment ? "Open" : "Set up"}</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .tf { display: flex; flex-direction: column; }
  .field, .block, .toggle-row { padding: 0.55rem 0.25rem; border-top: 1px solid var(--line); }
  .tf > :first-child { border-top: none; }
  .field { display: flex; align-items: center; justify-content: space-between; gap: 1rem; flex-wrap: wrap; }
  .block { display: flex; flex-direction: column; gap: 0.55rem; }
  .toggle-row { padding: 0; }
  .name { display: flex; flex-direction: column; gap: 0.1rem; }
  .name small { font-size: 0.8rem; }
  .warn { color: var(--warn); }
  .ctl { display: flex; align-items: center; gap: 0.5rem; }
  .ctl input { width: 7rem; text-align: right; font-variant-numeric: tabular-nums; }
  .unit { width: 2.6rem; color: var(--muted); font-size: 0.9rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(12.5rem, 1fr)); gap: 0.45rem; }
  .chip {
    display: flex; flex-direction: column; align-items: flex-start; gap: 0.15rem; text-align: left;
    padding: 12px 16px; border-radius: 18px; background: var(--high);
  }
  .chip b { font-weight: 600; font-size: 0.95rem; }
  .chip small { color: var(--muted); font-size: 0.78rem; line-height: 1.3; }
  .chip.on { background: var(--primary-container); color: var(--on-primary-container); border-color: var(--primary); }
  .chip.on small { color: inherit; }
</style>
