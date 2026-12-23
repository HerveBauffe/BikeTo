<script lang="ts">
  // The races of a plan (D-61): one row each, with the day, the name, what kind of race it is
  // (which picks the training) and how much it matters. Used by the plan wizard and by the
  // Calendar's "Races…". Past races are shown, not editable. The parent owns the list.
  import Icon from "./Icon.svelte";
  import Segmented from "./Segmented.svelte";
  import WizardDate from "./WizardDate.svelte";
  import { dayOf, type Day } from "./analytics";
  import type { PlanEvent } from "./plan";
  import { EVENT_KINDS, PRIORITIES, dayLabel, eventKind, newRace } from "./planWizard";

  let { races, min, onchange }: { races: PlanEvent[]; min: Day; onchange: (r: PlanEvent[]) => void } = $props();

  const today = dayOf();
  const set = (i: number, p: Partial<PlanEvent>) => onchange(races.map((r, k) => (k === i ? { ...r, ...p } : r)));
  const remove = (i: number) => onchange(races.filter((_, k) => k !== i));
  const add = () => onchange([...races, newRace(races, min)]);
</script>

<div class="races">
  {#each races as r, i (i)}
    {#if r.date < today}
      <div class="race past muted">{dayLabel(r.date)}: {r.name || "Race"}, done</div>
    {:else}
      <div class="race" role="group" aria-label={r.name || `Race ${i + 1}`}>
        <WizardDate label="Day" value={r.date} {min} onchange={(d) => set(i, { date: d })} />
        <label class="field grow">
          <span class="label">Name</span>
          <input type="text" maxlength="60" placeholder="Race name" value={r.name ?? ""} oninput={(e) => set(i, { name: e.currentTarget.value })} />
        </label>
        <label class="field">
          <span class="label">Type</span>
          <select value={r.kind} onchange={(e) => set(i, { kind: e.currentTarget.value as PlanEvent["kind"] })}>
            {#each EVENT_KINDS as k (k.value)}<option value={k.value}>{k.label}</option>{/each}
          </select>
          <span class="sub muted">{eventKind(r.kind).trains}</span>
        </label>
        <div class="field">
          <span class="label">Priority</span>
          <Segmented label="Priority" options={PRIORITIES} value={r.priority} onchange={(p) => set(i, { priority: p })} />
        </div>
        <button class="rm" aria-label={`Remove ${r.name || "this race"}`} title="Remove" onclick={() => remove(i)}><Icon name="trash" /></button>
      </div>
    {/if}
  {/each}
  <div class="foot">
    <button class="add" onclick={add}><Icon name="plus" size={16} />Add a race</button>
    <span class="muted hint">You arrive fresh at every race. The main one gets most of the hard sessions and the longest taper.</span>
  </div>
</div>

<style>
  .races { display: flex; flex-direction: column; gap: 6px; width: 100%; }
  .race { position: relative; display: flex; flex-wrap: wrap; align-items: flex-start; gap: 14px 20px; padding: 18px 72px 18px 22px; border-radius: 24px; background: var(--race, var(--low)); }
  .race.past { padding-block: 12px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1; min-width: 11rem; }
  .label, .sub { color: var(--muted); font-size: 0.9rem; }
  .field input, .field select { min-height: 48px; border-radius: 16px; }
  .rm { position: absolute; top: 14px; right: 14px; display: grid; place-items: center; width: 48px; height: 48px; padding: 0; background: transparent; color: var(--bad); }
  .foot { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 18px; margin-top: 6px; }
  .add { display: flex; align-items: center; gap: 8px; min-height: 48px; background: transparent; border-color: var(--outline); }
  .hint { flex: 1; min-width: 14rem; font-size: 0.94rem; }
</style>
