<script lang="ts">
  // "Rest days per week" (D-53): Auto (shows the value the rules resolve to) or 1 to 3. The rule
  // lives in Rust (`plan_rest_policy`); this only asks for the number to show. Used by the plan
  // wizard and by "Change my usual week".
  import { onMount } from "svelte";
  import Segmented from "./Segmented.svelte";
  import { planRestPolicy, type PlanRequest, type RestPolicy } from "./plan";
  import { restFromKey, restHelp, restKey, restOptions } from "./planWizard";

  let { request, value, onchange }: {
    /** Any request of the rider's profile; only its rest-days field is changed here. */
    request: PlanRequest;
    value: number | null;
    onchange: (v: number | null) => void;
  } = $props();

  let policy = $state<RestPolicy | null>(null);
  onMount(() => {
    planRestPolicy({ ...request, restDays: null }).then((p) => (policy = p)).catch(() => {});
  });
</script>

<div class="rest card">
  <div class="top">
    <b>Rest days per week</b>
    <Segmented label="Rest days per week" options={restOptions(policy?.minRest ?? null)} value={restKey(value)}
      onchange={(k) => onchange(restFromKey(k))} />
  </div>
  <p class="muted help">{restHelp(policy?.maxStreak ?? null)}</p>
</div>

<style>
  .rest { display: flex; flex-direction: column; gap: 8px; padding-block: 14px; }
  .top { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 24px; }
  .top b { font-weight: 600; }
  .help { margin: 0; font-size: 0.9rem; }
</style>
