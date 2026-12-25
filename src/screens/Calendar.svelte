<script lang="ts">
  // Four weeks from last week on (D-34, D-35, D-40) and History (the rides), opened from Today. A day with a ride done is
  // filled and shows the TSS ridden against the plan; activities that match no session show alone
  // (tap: the activity). Tap a chip: its sheet; drag it to another day (mouse: drag; touch:
  // long-press then drag): it stays where it is put and the plan adapts. Tap an empty day or a date:
  // "Add a workout". Days before today are never a target (Rust refuses them too).
  // Each week ends with its time and load, ridden against planned. On a computer the month fills the
  // window, and each ride shows its profile: as planned ahead, as ridden once done.
  // The ⋮ menu: new plan, races (D-61), usual week, export, delete (D-48).
  // Router anchors: "history" opens that view, "races" the plan's races.
  import { onMount, tick, untrack } from "svelte";
  import { innerWidth } from "svelte/reactivity/window";
  import { dayOf, rideProfiles, shiftDay, type Day, type RideProfile as Ridden } from "../lib/analytics";
  import { backTo, go, router } from "../lib/stores/router.svelte";
  import { library, refreshLibrary } from "../lib/stores/library.svelte";
  import { history, openActivity } from "../lib/stores/activities.svelte";
  import { onGarminSynced } from "../lib/stores/garmin.svelte";
  import * as activitiesApi from "../lib/activities";
  import {
    PHASE_LABELS, WEEKDAYS, calendarDay, calendarRange, isPlanRace, isRideSlot, planAdapt, planDelete, planExportZwo, sessionMove, sessionSchedule, unmatchedRides, viewWeeks, weekStartOf, VIEW_WEEKS,
    type Calendar, type PlannedSession,
  } from "../lib/plan";
  import {
    canTarget, compactHours, dayChips, dayNumber, dropTarget, durationText, pressDecision, rangeTitle,
    viewTotals, weekTotals, LONG_PRESS_MS, type CellRect, type DayChip,
  } from "../lib/calendarView";
  import { hoursLabel, longDate } from "../lib/dashboardView";
  import { sessionProfile, type SessionProfile } from "../lib/sessionProfile";
  import { isStrength } from "../lib/strength";
  import { emptyDayLabel, slotText } from "../lib/weekPlanner";
  import { pager, onSideways, swipeDir } from "../lib/panZoom";
  import Icon from "../lib/Icon.svelte";
  import Dialog from "../lib/Dialog.svelte";
  import LoadBar from "../lib/LoadBar.svelte";
  import MenuButton from "../lib/MenuButton.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import SessionSheet from "../lib/SessionSheet.svelte";
  import WorkoutPicker from "../lib/WorkoutPicker.svelte";
  import WorkoutProfile from "../lib/WorkoutProfile.svelte";
  import RideProfile from "../lib/RideProfile.svelte";
  import GroupRideSheet from "../lib/GroupRideSheet.svelte";
  import PlanRacesSheet from "../lib/PlanRacesSheet.svelte";
  import History from "./History.svelte";

  /** History, in place of the month. */
  let showHistory = $state(router.anchor === "history" || history.returnScroll != null);
  let today = $state(dayOf());
  let anchor = $state(dayOf());
  let cal = $state<Calendar | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);

  /** Overlays (one at a time). */
  let sheetId = $state<string | null>(null);
  let pickerDay = $state<Day | null>(null);
  let groupDay = $state<Day | null>(null);
  /** The plan's races are being edited (D-61). */
  let racesOpen = $state(false);
  let scheduling = $state(false);
  let confirmDelete = $state(false);

  /** Pointer drag in progress. */
  let drag = $state<{ id: string; title: string; color: string; from: Day; x: number; y: number; over: Day | null } | null>(null);

  const days = $derived(viewWeeks(anchor).flat());
  const rows = $derived(Array.from({ length: days.length / 7 }, (_, r) => days.slice(r * 7, r * 7 + 7)));
  const categoryOf = (id: string) => library.list.find((w) => w.id === id)?.category ?? null;
  const chipsByDay = $derived(days.map((d) => (cal ? dayChips(cal, d, categoryOf) : [])));
  const counts = $derived(chipsByDay.map((c) => c.length));
  /** Availability text per day (D-53): "Off", a planned "Rest" in the active plan, else the time. */
  const availText = $derived(days.map((d, i) => {
    const av = cal ? calendarDay(cal, d) : undefined;
    if (!av?.slot) return null;
    const inPlan = !!cal?.plan && cal.weeks.some((w) => w.start === weekStartOf(d));
    return emptyDayLabel(av.slot, inPlan, counts[i]);
  }));
  /** The slot in force per visible day (D-37): available time or rest, overridden days marked. */
  const availByDay = $derived(days.map((d) => (cal ? calendarDay(cal, d) : undefined)));
  const totals = $derived(cal ? rows.map((r) => weekTotals(cal!, r, today)) : []);
  const totalsShown = $derived(cal ? viewTotals(cal, days) : null);
  const plan = $derived(cal?.plan ?? null);
  const sheetItem = $derived.by(() => {
    if (!sheetId || !cal) return null;
    const i = cal.sessions.findIndex((s) => s.id === sheetId);
    return i < 0 ? null : { session: cal.sessions[i], state: cal.states.find((s) => s.id === sheetId) ?? null };
  });
  const sheetPhase = $derived(
    sheetItem ? cal?.weeks.find((w) => w.start === weekStartOf(sheetItem.session.date))?.phase ?? null : null,
  );

  /** A computer's window: room for the rides' profiles. */
  const broad = $derived((innerWidth.current ?? 0) >= 1200);
  let profiles = $state<Record<string, SessionProfile | null>>({});
  $effect(() => {
    if (!broad || showHistory) return;
    let live = true;
    for (const c of chipsByDay.flat()) {
      if (ahead(c) && !isStrength(c.session)) sessionProfile(c.session, library.list).then((p) => { if (live) profiles[c.id] = p; }).catch(() => {});
    }
    return () => { live = false; };
  });
  /** The ride a chip stands for, once ridden. */
  const riddenId = (c: DayChip) => (c.type === "activity" ? c.id : c.status === "done" && !isStrength(c.session) ? c.state?.activityId ?? null : null);
  /** The rides' profiles by activity id; null = asked for, or nothing to draw. */
  let ridden = $state.raw<Record<string, Ridden | null>>({});
  $effect(() => {
    if (!broad || showHistory) return;
    const ids = chipsByDay.flat().map(riddenId).filter((id) => id != null);
    const missing = ids.filter((id) => !(id in untrack(() => ridden)));
    if (!missing.length) return;
    ridden = { ...untrack(() => ridden), ...Object.fromEntries(missing.map((id) => [id, null])) };
    rideProfiles(missing).then((p) => (ridden = { ...ridden, ...p })).catch(() => {});
  });

  let loadToken = 0;
  async function load() {
    const token = ++loadToken;
    loading = true;
    today = dayOf();
    try {
      const c = await calendarRange(days[0], days[days.length - 1]);
      if (token !== loadToken) return;
      cal = c;
      error = null;
    } catch (e) {
      if (token === loadToken) error = String(e);
    }
    if (token === loadToken) loading = false;
  }

  /** Bring the plan up to date (a new day, new rides), then show it; not under a move. */
  async function adapt() {
    if (cal?.plan && (await planAdapt()) && !drag) await load();
  }

  // ---- navigation ----

  async function page(dir: 1 | -1) {
    anchor = shiftDay(anchor, dir * 7 * VIEW_WEEKS);
    await load();
  }
  // Sideways, by trackpad, Shift and the wheel or a finger, turns the page as the arrows do.
  const wheelPage = pager((dir) => { if (!drag) void page(dir); });
  let swipe: { id: number; x: number; y: number } | null = null;
  function swipeStart(e: PointerEvent) {
    swipe = e.pointerType === "mouse" || !e.isPrimary ? null : { id: e.pointerId, x: e.clientX, y: e.clientY };
  }
  function swipeEnd(e: PointerEvent) {
    const dir = swipe?.id === e.pointerId && !drag ? swipeDir(e.clientX - swipe.x, e.clientY - swipe.y) : 0;
    swipe = null;
    if (!dir) return;
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    void page(dir);
  }
  async function goToday() {
    anchor = dayOf();
    await load();
  }

  onMount(() => {
    if (!library.loaded) refreshLibrary();
    if (router.anchor === "races") racesOpen = true;
    // Back from an activity opened in History: return to the same place in the list.
    const scrollY = history.returnScroll;
    history.returnScroll = null;
    router.anchor = null;
    void load().then(async () => {
      void adapt();
      await tick();
      if (scrollY != null) window.scrollTo(0, scrollY);
    });

    const onTouchMove = (e: TouchEvent) => {
      if (drag) e.preventDefault();
    };
    window.addEventListener("touchmove", onTouchMove, { passive: false });
    // A Garmin sync may import activities (done sessions); not while a session is being moved.
    const offSynced = onGarminSynced(() => {
      void load().then(adapt);
    });
    return () => {
      offSynced();
      window.removeEventListener("touchmove", onTouchMove);
      endPress();
    };
  });

  async function moveSession(id: string, to: Day) {
    note = null;
    try {
      await sessionMove(id, to);
      if (!days.includes(to)) anchor = to;
      await load();
    } catch (e) {
      note = String(e);
      await load();
    }
  }

  // ---- drag (pointer events: mouse drag, touch long-press) ----

  let press: {
    chip: Extract<DayChip, { type: "session" }>; from: Day; pointerId: number; type: string; x0: number; y0: number; t0: number;
    timer: ReturnType<typeof setTimeout> | null; lastX: number; lastY: number;
  } | null = null;
  let suppressClick = false;

  /** Drop targets: today and later (no moves into the past). */
  function cellRects(): CellRect[] {
    return [...document.querySelectorAll<HTMLElement>("[data-cal-cell]")].filter((el) => canTarget(el.dataset.day!, today)).map((el) => {
      const r = el.getBoundingClientRect();
      return { day: el.dataset.day!, left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    });
  }

  function onChipDown(e: PointerEvent, c: DayChip, day: Day) {
    if (c.type !== "session" || !c.movable || (e.pointerType === "mouse" && e.button !== 0)) return;
    endPress();
    press = { chip: c, from: day, pointerId: e.pointerId, type: e.pointerType, x0: e.clientX, y0: e.clientY, t0: performance.now(), timer: null, lastX: e.clientX, lastY: e.clientY };
    if (e.pointerType !== "mouse") {
      press.timer = setTimeout(() => {
        if (press && !drag) beginDrag(press.lastX, press.lastY);
      }, LONG_PRESS_MS);
    }
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
  }

  function beginDrag(x: number, y: number) {
    if (!press) return;
    drag = { id: press.chip.id, title: press.chip.title, color: press.chip.color, from: press.from, x, y, over: dropTarget(x, y, cellRects()) };
    navigator.vibrate?.(15);
  }

  function onPointerMove(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointerId) return;
    press.lastX = e.clientX;
    press.lastY = e.clientY;
    if (!drag) {
      const d = pressDecision({ pointerType: press.type, dx: e.clientX - press.x0, dy: e.clientY - press.y0, heldMs: performance.now() - press.t0 });
      if (d === "drag") beginDrag(e.clientX, e.clientY);
      else if (d === "cancel") endPress();
      return;
    }
    e.preventDefault();
    drag.x = e.clientX;
    drag.y = e.clientY;
    drag.over = dropTarget(e.clientX, e.clientY, cellRects());
  }

  function onPointerUp(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointerId) return;
    const d = drag;
    endPress();
    if (!d) return;
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    if (d.over && d.over !== d.from) void moveSession(d.id, d.over);
  }

  function onPointerCancel(e: PointerEvent) {
    if (press && e.pointerId === press.pointerId) endPress();
  }

  function endPress() {
    if (press?.timer) clearTimeout(press.timer);
    press = null;
    drag = null;
    window.removeEventListener("pointermove", onPointerMove);
    window.removeEventListener("pointerup", onPointerUp);
    window.removeEventListener("pointercancel", onPointerCancel);
  }

  // ---- taps ----

  async function onChip(e: MouseEvent, c: DayChip, day: Day) {
    e.stopPropagation();
    if (suppressClick) return;
    const activityId = c.type === "activity" ? c.id : c.state?.activityId;
    if (activityId) {
      try {
        openActivity(await activitiesApi.get(activityId));
      } catch (err) {
        note = String(err);
      }
      return;
    }
    openSheet(c.id);
  }

  function onDayHead(e: MouseEvent, day: Day) {
    e.stopPropagation();
    if (!canTarget(day, today)) return;
    openPicker(day);
  }

  function onCell(day: Day, i: number) {
    if (suppressClick || !canTarget(day, today)) return;
    if (counts[i] === 0) openPicker(day);
  }

  // ---- overlays ----

  function openSheet(id: string) {
    sheetId = id;
  }
  function closeSheet() {
    sheetId = null;
  }

  function openPicker(day: Day) {
    pickerDay = day;
  }
  async function pick(workoutId: string) {
    const day = pickerDay;
    if (!day || scheduling) return;
    scheduling = true;
    try {
      await sessionSchedule(workoutId, day);
      pickerDay = null;
      await load();
    } catch (e) {
      note = String(e);
      pickerDay = null;
    }
    scheduling = false;
  }
  function openGroup() {
    groupDay = pickerDay;
    pickerDay = null;
  }
  async function groupAdded() {
    groupDay = null;
    await load();
  }
  function closePicker() {
    pickerDay = null;
  }

  async function onSessionChanged(s: PlannedSession | null) {
    if (!s) sheetId = null;
    await load();
  }

  function newPlan() {
    go("plan");
  }

  function editRaces() {
    racesOpen = true;
  }
  async function racesSaved() {
    racesOpen = false;
    note = "Races saved. Your plan now trains for them.";
    await load();
  }

  function editGrid() {
    go("planGrid");
  }

  async function exportPlan() {
    if (!plan) return;
    try {
      const where = await planExportZwo(plan.id);
      note = where ? `Saved: ${where}` : null;
    } catch (e) {
      note = String(e);
    }
  }

  function askDelete() {
    confirmDelete = true;
  }
  function closeDelete() {
    confirmDelete = false;
  }
  async function doDelete() {
    if (!plan) return;
    const id = plan.id;
    confirmDelete = false;
    try {
      await planDelete(id);
      note = "Plan deleted. Your rides stay.";
    } catch (e) {
      note = String(e);
    }
    await load();
  }

  const chipLabel = (c: DayChip) =>
    c.type === "activity"
      ? `${c.title}, done, ${durationText(c.durationMin)}${c.tss != null ? `, ${c.tss} TSS` : ""}`
      : `${c.title}, ${durationText(c.durationMin)}${c.tss != null ? `, ${c.tss} TSS` : ""}, ${c.status}${c.eased ? ", eased" : ""}${c.movedFrom ? `, moved from ${c.movedFrom}` : ""}`;
  const menu = $derived([
    { label: "New plan…", onclick: newPlan },
    { label: "Races…", disabled: !plan, onclick: editRaces },
    { label: "Change my usual week…", disabled: !plan, onclick: editGrid },
    { label: "Export plan (.zwo)", disabled: !plan, onclick: exportPlan },
    { label: "Delete plan…", disabled: !plan, danger: true, onclick: askDelete },
  ]);
  const ahead = (c: DayChip): c is Extract<DayChip, { type: "session" }> => c.type === "session" && (c.status === "planned" || c.status === "today");
  const isDoneRide = (c: DayChip) => (c.type === "activity" ? true : c.status === "done" && !isStrength(c.session));
</script>

{#snippet dayHead(d: Day, i: number)}
  {@const av = availByDay[i]}
  <button class="dhead" onclick={(e) => onDayHead(e, d)}
    aria-label={`${longDate(d)}${d === today ? ", today" : ""}${av?.slot ? `, ${availText[i] ?? slotText(av.slot)}${av.overridden ? " (changed)" : ""}` : ""}${canTarget(d, today) ? ". Add a workout" : ""}`}>
    <b>{dayNumber(d)}</b>
    {#if av?.overridden && av.slot}<span class="changed" title={`Changed in My time: ${slotText(av.slot)}`}></span>{/if}
    <span class="mark">{#if chipsByDay[i].some(isDoneRide)}<Icon name="check" size={20} />{:else if canTarget(d, today)}<span class="add"><Icon name="plus" size={18} /></span>{/if}</span>
  </button>
{/snippet}

{#snippet monthChip(chip: DayChip, d: Day)}
  {@const s = chip.type === "session" ? chip : null}
  {@const lift = !!s && isStrength(s.session)}
  <button class="chip mchip {s ? s.status : 'activity'}" class:lift class:lifted={drag?.id === chip.id} aria-label={chipLabel(chip)}
    onpointerdown={(e) => onChipDown(e, chip, d)} onclick={(e) => onChip(e, chip, d)} oncontextmenu={(e) => e.preventDefault()}>
    <span class="mname">{#if lift}<Icon name={s?.status === "done" ? "check" : "watch"} size={14} />{:else}<i style:background={chip.color}></i>{/if}<span class="ctitle">{chip.title}</span></span>
    {#if !lift}
      {#if s?.status !== "missed" && s?.status !== "skipped"}<span class="time">{compactHours(s?.doneMin ?? chip.durationMin)}</span>{/if}
      {#if broad && s && ahead(s) && profiles[s.id]?.segments.length}{@const p = profiles[s.id]!}<span class="mini"><WorkoutProfile segments={p.segments} durationS={p.durationS} /></span>
      {:else if broad && ridden[riddenId(chip) ?? ""]}<span class="mini"><RideProfile profile={ridden[riddenId(chip)!]!} /></span>{/if}
      <span class="short">{s?.status === "missed" ? "Missed" : s?.status === "skipped" ? "Skipped" : compactHours(s?.doneMin ?? chip.durationMin)}</span>
      {#if chip.tss != null && s?.status !== "missed" && s?.status !== "skipped"}<span class="stss"><b>{chip.tss}</b> TSS</span>{/if}
      <span class="cmeta">
        {#if s?.plannedTss != null && s.tss != null}<LoadBar done={s.tss} planned={s.plannedTss} />
        {:else if s?.status === "missed"}<span class="hint warn">Missed</span>
        {:else if s?.status === "skipped"}Skipped
        {:else if chip.tss != null}{chip.tss} TSS{s?.eased ? ", eased" : ""}
        {:else}{durationText(chip.durationMin)}{/if}
      </span>
    {/if}
  </button>
{/snippet}

<!-- A week's time or load: ridden of planned with its bar; what is planned alone, or ridden alone. -->
{#snippet sum(done: number, planned: number, text: (v: number) => string, unit: string, when: "past" | "now" | "ahead")}
  {#if when === "ahead" && planned}<span class="plain"><b>{text(planned)}</b> {unit} planned</span>
  {:else if planned}<span title={when === "now" ? "Ridden, of what the week will come to" : "Ridden, of the plan"}><LoadBar {done} {planned} {text} {unit} diff={when !== "now"} /></span>
  {:else if done}<span class="plain"><b>{text(done)}</b> {unit}</span>{/if}
{/snippet}

<div class="page" class:month={!showHistory} class:dragging={!!drag}>
  <div class="head">
    <button class="icon backbtn" aria-label="Back to Today" onclick={() => backTo("home")}><Icon name="left" /></button>
    <h1>{showHistory ? "History" : rangeTitle(days[0], days[days.length - 1], today)}</h1>
    {#if !showHistory}
      <div class="nav">
        <button class="icon" aria-label="Earlier" onclick={() => page(-1)}><Icon name="left" /></button>
        <button class="now" onclick={goToday}>Today</button>
        <button class="icon" aria-label="Later" onclick={() => page(1)}><Icon name="chevron" /></button>
      </div>
      <span class="range" aria-live="polite">
        {#if totalsShown}
          {@const time = `${compactHours(totalsShown.doneMin)}${totalsShown.plannedMin ? ` of ${compactHours(totalsShown.plannedMin)}` : ""}`}
          <span class="muted" title={time}><span class="hrs">{`${time}, `}</span>{Math.round(totalsShown.doneTss)}{totalsShown.plannedTss ? ` of ${Math.round(totalsShown.plannedTss)}` : ""} TSS</span>
        {/if}
      </span>
    {/if}
    <div class="right">
      <Segmented label="Calendar view" value={showHistory ? "history" : "month"} onchange={(v) => (showHistory = v === "history")}
        options={[{ value: "month", label: "Month" }, { value: "history", label: "History" }]} />
      <MenuButton label="Plan: new, races, usual week, export, delete" items={menu} />
    </div>
  </div>

  {#if error}<p class="error">{error}</p>{/if}
  {#if note}<p class="note muted">{note}</p>{/if}

  {#if showHistory}
    <History />
  {:else}
  {#if cal && !plan}
    <section class="card empty">
      <div>
        <b>No training plan yet</b>
        <span class="muted">A plan spreads your rides over the weeks towards a goal or your races, and adapts to the days you can ride. You can still add workouts to any day.</span>
      </div>
      <button class="primary" onclick={() => go("plan")}>Create a training plan</button>
    </section>
  {/if}

  <div class="grid" class:stale={loading} role="presentation" {@attach onSideways(wheelPage)} onpointerdown={swipeStart} onpointerup={swipeEnd} onpointercancel={() => (swipe = null)}>
    <div class="wdrow">{#each WEEKDAYS as w (w)}<span>{w}</span>{/each}<span class="wt"></span></div>
    {#each rows as row, r (row[0])}
      <div class="row">
        {#each row as d, c (d)}
          {@const i = r * 7 + c}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div
            class="cell" role="presentation" data-cal-cell data-day={d}
            class:today={d === today} class:past={d < today}
            class:target={drag && drag.over === d}
            class:empty={counts[i] === 0} class:done={chipsByDay[i].some(isDoneRide)}
            onclick={() => onCell(d, i)}
          >
            {@render dayHead(d, i)}
            {#each chipsByDay[i] as chip (chip.type + chip.id)}{@render monthChip(chip, d)}{/each}
          </div>
        {/each}
        {#if totals[r]}
          {@const t = totals[r]}
          {@const when = t.current ? "now" : row[0] > today ? "ahead" : "past"}
          <div class="wtot">
            {#if t.week}<span class="phase">{PHASE_LABELS[t.week.phase]}, week {t.week.index}</span>{/if}
            {@render sum(t.doneMin, t.plannedMin, compactHours, "", when)}
            {@render sum(t.doneTss, t.plannedTss, (v) => String(Math.round(v)), "TSS", when)}
          </div>
        {/if}
      </div>
    {/each}
  </div>
  {/if}
</div>

{#if drag}
  <div class="dragghost" style:left={`${drag.x}px`} style:top={`${drag.y}px`} style:--c={drag.color} aria-hidden="true">
    {drag.title}{#if drag.over && drag.over !== drag.from}<small> → {longDate(drag.over)}</small>{/if}
  </div>
{/if}

{#if sheetItem}
  <SessionSheet session={sheetItem.session} sessionState={sheetItem.state} phase={sheetPhase} rides={cal ? unmatchedRides(cal, sheetItem.session.date) : []}
    onclose={closeSheet} onchanged={onSessionChanged} />
{/if}

{#if pickerDay}
  <WorkoutPicker day={pickerDay} busy={scheduling} onpick={pick} ongroup={openGroup} onclose={closePicker} />
{/if}

{#if groupDay}
  <GroupRideSheet day={groupDay} onadded={groupAdded} onclose={() => (groupDay = null)} />
{/if}

{#if racesOpen && plan}
  <PlanRacesSheet {plan} {today} onsaved={racesSaved} onclose={() => (racesOpen = false)} />
{/if}

{#if confirmDelete && plan}
  <Dialog title={`Delete ${plan.name}?`} keep="Keep the plan" confirm="Delete plan" danger onclose={closeDelete} onconfirm={doDelete}>
    <p>The plan and its sessions go. Your rides stay.</p>
  </Dialog>
{/if}

<style>
  .head { display: flex; align-items: center; gap: 10px 20px; flex-wrap: wrap; min-height: 56px; margin-bottom: 12px; }
  h1 { margin: 0; font-size: 2.2rem; }
  .nav { display: flex; align-items: center; gap: 12px; }
  .nav button { height: 48px; }
  .nav .icon { display: grid; place-items: center; width: 48px; padding: 0; }
  .now { padding: 0 20px; background: var(--secondary-container); color: var(--on-secondary-container); font-weight: 600; }
  .range .muted { display: block; font-size: 0.88rem; font-weight: 400; font-variant-numeric: tabular-nums; }
  .right { margin-left: auto; display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .note { margin: 0 0 10px; word-break: break-word; }
  .empty.card { display: flex; align-items: center; justify-content: space-between; gap: 1rem; flex-wrap: wrap; margin-bottom: 12px; }
  .empty.card div { display: flex; flex-direction: column; gap: 0.25rem; max-width: 46rem; }
  .empty.card button { min-height: 52px; }

  .grid { display: flex; flex-direction: column; gap: 4px; touch-action: pan-y; }
  .grid.stale { opacity: 0.75; transition: opacity 0.2s; }
  .row { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 6px; }
  .cell { position: relative; display: flex; flex-direction: column; min-width: 0; min-height: 134px; padding: 4px; border-radius: 18px; background: var(--low); border: 2px solid transparent; }
  .cell.empty { cursor: pointer; background: transparent; border: 1.5px dashed var(--line); }
  .cell.empty.past { cursor: default; }
  .cell.done { background: var(--primary-container); color: var(--on-primary-container); }
  .cell.today:not(.done) { background: var(--high); }
  .cell.today { border: 2px solid var(--now); }
  .dragging .cell.past:not(.today) { opacity: 0.55; }
  .cell.target { border: 2px dashed var(--primary); }

  .dhead { display: flex; align-items: center; gap: 6px; min-height: 30px; padding: 2px 8px; border-radius: 14px; background: transparent; color: inherit; text-align: left; }
  .dhead b { font-size: 1.06rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  .mark { display: flex; margin-left: auto; color: var(--primary); }
  .add { opacity: 0; color: var(--muted); }
  .dhead:hover .add, .dhead:focus-visible .add, .cell.empty .add { opacity: 1; }
  .changed { width: 7px; height: 7px; border-radius: 50%; background: var(--primary); }

  .chip {
    flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: stretch; gap: 3px; padding: 4px 8px 6px; border-radius: 14px;
    background: transparent; color: inherit; font-weight: 400; text-align: left;
    touch-action: pan-y; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none;
  }
  .chip:hover { background: color-mix(in srgb, currentColor 7%, transparent); }
  .ctitle { font-size: 0.9rem; line-height: 1.28; font-weight: 600; overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow-wrap: anywhere; }
  .cmeta { margin-top: auto; font-size: 0.84rem; color: var(--muted); font-variant-numeric: tabular-nums; }
  .done .cmeta { color: inherit; }
  .hint { font-size: 0.82rem; color: var(--muted); }
  .done .hint { color: inherit; opacity: 0.8; }
  .hint.warn { color: var(--warn); font-weight: 600; }
  .chip.skipped .ctitle { text-decoration: line-through; }
  .chip.skipped { color: var(--muted); }
  .chip.lift { flex: none; flex-direction: row; align-items: center; gap: 6px; min-height: 28px; padding-block: 2px; }
  .lift .ctitle { font-size: 0.88rem; font-weight: 500; -webkit-line-clamp: 1; line-clamp: 1; }
  .lifted { opacity: 0.35; }
  .dragging, .dragging * { cursor: grabbing; user-select: none; }
  .dragghost {
    position: fixed; z-index: 20; pointer-events: none; transform: translate(-50%, -130%); padding: 10px 18px; border-radius: 22px;
    font-weight: 600; white-space: nowrap; background: var(--highest); box-shadow: 0 8px 24px rgb(0 0 0 / 0.45);
  }
  .dragghost small { color: var(--muted); font-weight: 400; }

  .row, .wdrow { grid-template-columns: repeat(7, minmax(0, 1fr)) 118px; }
  .wdrow { display: grid; gap: 6px; font-size: 0.88rem; color: var(--muted); }
  .wdrow span { padding-left: 14px; }
  .cell { min-height: 104px; border-radius: 16px; }
  .dhead { min-height: 26px; }
  .mchip { gap: 2px; padding-bottom: 4px; }
  .mname { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .mname i { flex: none; width: 5px; height: 16px; border-radius: 2.5px; filter: var(--zone-filter); }
  .mchip .ctitle { display: block; min-width: 0; font-size: 0.82rem; white-space: nowrap; text-overflow: ellipsis; }
  .mchip .cmeta { font-size: 0.78rem; }
  .wtot { display: flex; flex-direction: column; justify-content: flex-start; gap: 8px; min-width: 0; padding: 10px 0 0 8px; font-size: 0.88rem; font-variant-numeric: tabular-nums; }
  .plain { color: var(--muted); }
  .plain b { font-size: 1.06rem; font-weight: 700; color: var(--text); }
  .phase { font-size: 0.82rem; font-weight: 600; }
  .hrs, .time { display: none; }

  @media (max-width: 960px) {
    .chip { padding-inline: 5px; }
    .dhead { padding-inline: 5px; }
    .ctitle { font-size: 0.8rem; }
    .cmeta, .hint { font-size: 0.75rem; }
    .row, .wdrow { grid-template-columns: repeat(7, minmax(0, 1fr)) 96px; }
    .mname i { display: none; }
  }
  .short, .stss { display: none; }
  .backbtn { display: grid; place-items: center; width: 48px; height: 48px; padding: 0; }
  .range { font-weight: 600; }

  /* A computer: the four weeks fill the window, each day with its time and the profile of its ride. */
  @media (min-width: 1200px) {
    .row, .wdrow { grid-template-columns: repeat(7, minmax(0, 1fr)) clamp(168px, 12vw, 220px); }
    .row, .grid { gap: 8px; }
    .cell { min-height: 124px; padding: 6px; }
    .wtot { gap: 14px; padding: 10px 4px 0 14px; }
    .phase { font-size: 0.94rem; }
    .hrs { display: inline; }
    .mname { align-items: flex-start; }
    .mname i { margin-top: 2px; }
    .mchip .ctitle { display: -webkit-box; font-size: 0.92rem; white-space: normal; }
    .lift .mname { align-items: center; }
    .mchip .cmeta { font-size: 0.86rem; }
    .time { display: block; color: var(--muted); font-size: 0.86rem; font-variant-numeric: tabular-nums; }
    .done .time { color: inherit; }
    .mini { flex: 0 1 44px; min-height: 0; margin: 4px 0; pointer-events: none; }
  }
  @media (min-width: 1200px) and (max-height: 899px) { .mini { flex-basis: 28px; margin: 2px 0; } }
  @media (max-width: 1199px) { .wtot :global(.diff) { display: none; } }
  @media (min-width: 1200px) and (min-height: 700px) {
    .month { display: flex; flex-direction: column; min-height: calc(100dvh - var(--safe-t) - 1.75rem - 2rem); }
    .month .grid { flex: 1; }
    .month .row { flex: 1 0 0; }
  }

  /* A phone: seven narrow columns, no weekly totals (they are on Today); a chip is its colour and time. */
  @media (max-width: 599px) {
    .head { gap: 8px; }
    h1 { flex: 1; font-size: 1.25rem; white-space: nowrap; }
    .right { margin: 0; width: 100%; justify-content: space-between; }
    .nav { gap: 4px; }
    .row, .wdrow { grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 3px; }
    .wt, .wtot, .add, .mark { display: none; }
    .wdrow span { padding: 0; text-align: center; }
    .cell { min-height: 84px; padding: 2px; border-radius: 12px; }
    .dhead { justify-content: center; padding: 0; }
    .chip { padding: 3px 2px; border-radius: 8px; }
    .mname i { display: block; width: 100%; height: 4px; }
    .mname { flex-direction: column; align-items: stretch; gap: 3px; }
    .mchip .ctitle, .mchip .cmeta { display: none; }
    .short { display: block; font-size: 0.75rem; text-align: center; font-variant-numeric: tabular-nums; }
    .chip.lift { justify-content: center; }
    /* The four weeks share the height between the header and the bottom bar (App's padding, a little less under it). */
    .month { display: flex; flex-direction: column; min-height: calc(100dvh - var(--safe-t) - var(--nav-h) - 1.25rem); margin-bottom: -1rem; }
    .month .grid { flex: 1; }
    .month .row { flex: 1 0 0; }
  }
  @media (max-width: 599px) and (min-height: 700px) {
    .stss { display: block; margin-top: 4px; font-size: 0.68rem; line-height: 1.25; text-align: center; color: var(--muted); font-variant-numeric: tabular-nums; }
    .stss b { display: block; font-size: 0.88rem; font-weight: 600; }
    .done .stss { color: inherit; }
  }
</style>
