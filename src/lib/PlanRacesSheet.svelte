<script lang="ts">
  // Change the races of the active plan (D-61), from the Calendar's Plan menu. Saving lays the
  // plan out again towards them.
  import PlanRaces from "./PlanRaces.svelte";
  import type { Day } from "./analytics";
  import Sheet from "./Sheet.svelte";
  import { planEvents, planSetEvents, type Plan, type PlanEvent } from "./plan";
  import { cleanRaces, racesProblem } from "./planWizard";

  let { plan, today, onsaved, onclose }: { plan: Plan; today: Day; onsaved: () => void; onclose: () => void } = $props();

  // svelte-ignore state_referenced_locally
  let races = $state<PlanEvent[]>(planEvents(plan.request));
  let busy = $state(false);
  let message = $state<string | null>(null);
  // Without races the plan keeps its length.
  const problem = $derived(races.length ? racesProblem(races) : null);

  const close = () => { if (!busy) onclose(); };

  async function save() {
    if (busy || problem) return;
    busy = true;
    message = null;
    try {
      await planSetEvents(plan.id, cleanRaces($state.snapshot(races) as PlanEvent[]));
      onsaved();
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }
</script>

<Sheet label="Races" onclose={close}>
  <div class="body">
    <h2>Races</h2>
    <p class="muted">{plan.name} runs to the last race and trains for all of them.</p>
    <PlanRaces {races} min={today} onchange={(r) => { races = r; message = null; }} />
    {#if message ?? problem}<p class="error">{message ?? problem}</p>{/if}
    <div class="actions">
      <button disabled={busy} onclick={close}>Cancel</button>
      <button class="primary" disabled={busy || !!problem} onclick={save}>{busy ? "Saving…" : "Save races"}</button>
    </div>
  </div>
</Sheet>

<style>
  .body { display: flex; flex-direction: column; gap: 12px; --race: var(--mid); }
  h2 { margin: 0; font-size: 1.62rem; }
  p { margin: 0; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 8px; }
  .actions button { min-height: 56px; padding: 0 30px; border-radius: 28px; font-weight: 600; }
  .actions button:not(.primary) { background: transparent; }
</style>
