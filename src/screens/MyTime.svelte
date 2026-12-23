<script lang="ts">
  // "My time" (D-37): the next 7 days, each with the time there is or off, and the ride the plan would
  // put there. Each edit is tried on the plan (nothing stored); Done makes them all, as one change
  // with one Undo. ⋮: a day back to usual, and Reset week (which asks first).
  import { onDestroy, onMount } from "svelte";
  import { dayNumber, durationText } from "../lib/calendarView";
  import Dialog from "../lib/Dialog.svelte";
  import { longDate } from "../lib/dashboardView";
  import MenuButton from "../lib/MenuButton.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import { WEEKDAYS, availabilityWindow, isRideSlot, planAdapt, weekReset, weekdayOf, type AvailabilityWindow, type DaySlot, type WindowDay } from "../lib/plan";
  import { RIDE_MIN } from "../lib/planWizard";
  import { back, go } from "../lib/stores/router.svelte";
  import { clearChange, lastChange, makeChange } from "../lib/stores/week.svelte";
  import { isStrength } from "../lib/strength";
  import TimeStepper from "../lib/TimeStepper.svelte";
  import { wasText, weekPreview, type WeekPreview } from "../lib/week";
  import { changedDays, draftOf, isUnusual, resetNote, riddenOn, slotText } from "../lib/weekPlanner";

  let win = $state<AvailabilityWindow | null>(null);
  let draft = $state<DaySlot[]>([]);
  let seen = $state<WeekPreview | null>(null);
  let trying = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let confirmReset = $state(false);

  const edits = $derived(win ? changedDays(win.days, draft) : []);
  const rides = (d: WindowDay) => d.sessions.filter((s) => !isStrength(s) && !s.skipped);
  /** The days as they would be. */
  const days = $derived((edits.length && seen ? seen.window : win)?.days ?? []);
  const tss = $derived(win ? win.days.flatMap(rides).reduce((t, s) => t + s.targetTss, 0) : 0);
  const after = $derived(edits.length && seen ? seen.tssAfter : tss);

  async function load() {
    try {
      win = await availabilityWindow();
      draft = draftOf(win.days);
      [seen, error] = [null, null];
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => void load().then(async () => {
    if ((await planAdapt()) && !edits.length) await load();
  }));

  let timer: ReturnType<typeof setTimeout> | null = null;
  let asked = 0;
  onDestroy(() => timer && clearTimeout(timer));

  function setDay(i: number, s: DaySlot): void {
    draft = draft.map((d, k) => (k === i ? s : d));
    if (timer) clearTimeout(timer);
    const mine = ++asked;
    if (!edits.length) {
      [seen, trying] = [null, false];
      return;
    }
    trying = true;
    timer = setTimeout(async () => {
      try {
        const r = await weekPreview({ type: "slots", days: edits });
        if (mine === asked) [seen, error] = [r, null];
      } catch (e) {
        if (mine === asked) error = String(e);
      }
      if (mine === asked) trying = false;
    }, 200);
  }
  const flip = (i: number) => {
    const s = draft[i];
    const usual = win?.days[i].usual?.minutes ?? 0;
    setDay(i, isRideSlot(s) ? { ...s, ride: false } : { ride: true, minutes: s.minutes || usual || 2 * RIDE_MIN });
  };

  const leave = () => {
    if (!back()) go("home", true);
  };
  async function done() {
    if (busy) return;
    if (!edits.length) return leave();
    busy = true;
    try {
      await makeChange({ type: "slots", days: edits });
      leave();
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }
  async function reset() {
    confirmReset = false;
    busy = true;
    try {
      const n = await weekReset();
      clearChange();
      lastChange.text = resetNote(n);
      leave();
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  const menu: { label: string; disabled?: boolean; onclick: () => void }[] = $derived([
    ...(win?.days ?? []).flatMap((d, i) => (draft[i] && isUnusual(d, draft[i]) && !riddenOn(d)
      ? [{ label: `${WEEKDAYS[weekdayOf(d.date)]} back to usual: ${slotText(d.usual)}`, onclick: () => setDay(i, { ...d.usual! }) }] : [])),
    { label: "Reset week…", disabled: !win?.hasPlan, onclick: () => (confirmReset = true) },
  ]);
</script>

<PageHead title="My time" sub="The next 7 days" back="Cancel" onback={leave}>
  {#snippet actions()}<MenuButton label="More: back to usual, reset week" items={menu} />{/snippet}
</PageHead>

{#if error}<p class="error" role="alert">{error}</p>{/if}

<ol class:trying>
  {#each win?.days ?? [] as d, i (d.date)}
    {@const slot = draft[i]}
    {@const ridden = riddenOn(d)}
    {@const hit = edits.length ? seen?.changed.find((c) => c.date === d.date) : null}
    {@const now = days[i] ? rides(days[i]) : []}
    <li>
      <div class="line">
        <span class="date">{i ? WEEKDAYS[weekdayOf(d.date)] : "Today"}<b>{dayNumber(d.date)}</b></span>
        <div class="time">
          {#if ridden}<span class="muted">Ridden</span>
          {:else if isRideSlot(slot)}<TimeStepper {slot} label={`Time on ${longDate(d.date)}`} onchange={(s) => setDay(i, s)} />
          {:else}<span class="muted">Off</span>{/if}
        </div>
        <button class="switch" role="switch" aria-checked={isRideSlot(slot)} aria-label={`Can ride on ${longDate(d.date)}`} disabled={ridden} onclick={() => flip(i)}><i></i></button>
      </div>
      <p class:hit>
        {now.map((s) => `${s.title}, ${durationText(s.durationMin)}`).join("; ") || "Rest"}{#if hit}, {wasText(hit.was, now)}{/if}
      </p>
    </li>
  {/each}
</ol>

<footer>
  <div aria-live="polite"><b>{Math.round(after)} TSS</b><span>{Math.round(after) === Math.round(tss) ? "in 7 days, as planned" : `in 7 days, was ${Math.round(tss)}`}</span></div>
  <button onclick={leave}>Cancel</button>
  <button class="primary" disabled={busy || !win} onclick={done}>Done</button>
</footer>

{#if confirmReset}
  <Dialog title="Reset the week?" keep="Keep it" confirm="Reset week" onclose={() => (confirmReset = false)} onconfirm={reset}>
    <p>The sessions you moved, changed or skipped in the next 7 days go back to the plan.</p>
  </Dialog>
{/if}

<style>
  ol { display: grid; gap: 3px; max-width: 640px; margin: 0; padding: 0 0 96px; list-style: none; }
  li { padding: 8px 14px 10px 10px; border-radius: 8px; background: var(--low); }
  li:first-child { border-radius: 24px 24px 8px 8px; }
  li:last-child { border-radius: 8px 8px 24px 24px; }
  .line { display: flex; align-items: center; gap: 8px; }
  .date { flex: none; width: 3rem; color: var(--muted); text-align: center; font-size: 0.8rem; line-height: 1.2; }
  .date b { display: block; color: var(--text); font-size: 1.12rem; }
  .time { flex: 1; display: grid; place-items: center; min-height: 48px; font-size: 1.06rem; }
  .switch { flex: none; width: 56px; height: 48px; padding: 8px 2px; background: transparent; }
  .switch i { display: block; position: relative; width: 52px; height: 32px; border-radius: 16px; background: var(--highest); }
  .switch i::after { content: ""; position: absolute; top: 5px; left: 5px; width: 22px; height: 22px; border-radius: 50%; background: var(--outline); transition: transform 0.15s; }
  .switch[aria-checked="true"] i { background: var(--primary); }
  .switch[aria-checked="true"] i::after { transform: translateX(20px); background: var(--on-primary); }
  li p { margin: 2px 0 0 56px; color: var(--muted); font-size: 0.9rem; transition: opacity 0.15s; }
  li p.hit { color: var(--now); font-weight: 600; }
  .trying p { opacity: 0.6; }
  footer {
    position: fixed; z-index: 7; left: var(--nav-w); right: 0; bottom: var(--nav-h); display: flex; align-items: center; gap: 8px;
    padding: 10px 16px; background: var(--mid);
  }
  footer div { flex: 1; min-width: 0; }
  footer b { display: block; }
  footer span { color: var(--muted); font-size: 0.82rem; }
  footer button { min-height: 48px; }
  @media (prefers-reduced-motion: reduce) { .switch i::after, li p { transition: none; } }
</style>
