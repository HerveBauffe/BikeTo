<script lang="ts">
  // Add a group ride on a calendar day (D-56): a title, how long, and how it will feel. It is
  // saved at once and the plan adapts around it.
  import Sheet from "./Sheet.svelte";
  import { addGroupRide, type GroupFeel } from "./plan";
  import { GROUP_FEELS, groupEstimate } from "./groupRide";
  import { durationText } from "./calendarView";
  import { parseHm } from "./planWizard";
  import { longDate } from "./dashboardView";
  import type { Day } from "./analytics";
  import Segmented from "./Segmented.svelte";
  import Stepper from "./Stepper.svelte";

  let { day, onadded, onclose }: {
    day: Day;
    onadded: () => void;
    onclose: () => void;
  } = $props();

  const MIN = 30, MAX = 600, STEP = 15;
  let title = $state("");
  let durationMin = $state(120);
  let feel = $state<GroupFeel>("steady");
  let busy = $state(false);
  let message = $state<string | null>(null);

  const tss = $derived(groupEstimate(durationMin, feel));
  const clamp = (m: number) => Math.min(MAX, Math.max(MIN, Math.round(m / STEP) * STEP));

  const close = () => { if (!busy) onclose(); };

  async function submit() {
    if (busy) return;
    busy = true;
    message = null;
    try {
      await addGroupRide(title.trim() || "Group ride", day, durationMin, feel);
      onadded();
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }
</script>

<Sheet label="Add a group ride" onclose={close}>
  <div class="body">
    <div class="head">
      <div><h2>Group ride</h2><p class="muted">{longDate(day)}</p></div>
      <p class="est"><b>{Math.round(tss)}</b> TSS, about</p>
    </div>
    <div class="row">
      <label class="field grow">
        <span class="label">Name</span>
        <input type="text" maxlength="60" placeholder="Group ride" bind:value={title} />
      </label>
      <Stepper label="Length" value={durationMin} format={durationText} parse={(t) => { const m = parseHm(t); return m == null ? null : clamp(m); }} width="5.5rem"
        onstep={(d) => (durationMin = clamp(durationMin + d * STEP))} onset={(v) => (durationMin = clamp(v))} />
      <div class="field">
        <span class="label">How it will feel</span>
        <Segmented label="How it will feel" value={feel} onchange={(f) => (feel = f)} options={GROUP_FEELS} />
      </div>
    </div>
    <p class="muted">The plan fits around it. The ride from your watch then sets the real load.</p>
    {#if message}<p class="error">{message}</p>{/if}
    <div class="actions">
      <button disabled={busy} onclick={close}>Cancel</button>
      <button class="primary" disabled={busy} onclick={submit}>Add to the calendar</button>
    </div>
  </div>
</Sheet>

<style>
  .body { display: flex; flex-direction: column; gap: 18px; }
  p { margin: 0; }
  h2 { margin: 0; font-size: 1.62rem; }
  .head { display: flex; justify-content: space-between; gap: 16px; }
  .est { color: var(--muted); font-weight: 500; }
  .est b { color: var(--text); font-size: 2.4rem; font-weight: 800; line-height: 1.1; }
  .row { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 16px 28px; }
  .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .grow { flex: 1 1 15rem; }
  .field input { min-height: 48px; border-radius: 16px; }
  .label { color: var(--muted); font-size: 0.9rem; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 8px; }
  .actions button { min-height: 56px; padding: 0 30px; border-radius: 28px; font-weight: 600; }
  .actions button:not(.primary) { background: transparent; }
</style>
