<script lang="ts">
  // Ride page (D-64). Upright: the interval dial, power against its target, the next two steps.
  // On its side: the time left and power as large as they fit, plus every step on a big screen.
  // Both have the workout chart and big touch controls. A free ride has power, the gear and the
  // last 10 minutes instead.
  // Controller and keyboard input arrive as Actions through the ride layer (src/lib/input.ts);
  // the in-ride menu has its own small fixed mapping (D-36).
  import { onMount, tick } from "svelte";
  import Icon from "../lib/Icon.svelte";
  import IntervalDial from "../lib/IntervalDial.svelte";
  import WorkoutChart from "../lib/WorkoutChart.svelte";
  import StepList from "../lib/StepList.svelte";
  import ButtonGlyph from "../lib/ButtonGlyph.svelte";
  import ButtonHint from "../lib/ButtonHint.svelte";
  import { dispatch, pushLayer, RIDE_COMMANDS, intensityStep, type Action, type Source } from "../lib/input";
  import { createConfirm, CONFIRM_WINDOW_MS } from "../lib/confirm";
  import type { Button } from "../lib/devices";
  import { speed, speedUnit } from "../lib/settings";
  import { settings } from "../lib/stores/settings.svelte";
  import { ZONES, isOpenEnded, zoneColor, zoneIndex } from "../lib/chart";
  import { clock, num, vsTarget } from "../lib/format";
  import { powerGap, timeTile } from "../lib/rideTiles";
  import { blockName } from "../lib/segmentInfo";
  import { groupRows, groupSteps, stepColor, stepLength, stepTarget } from "../lib/steps";
  import { session, send, endRide, leave } from "../lib/stores/session.svelte";
  import { currentHr, devices, smoothedPower } from "../lib/stores/devices.svelte";
  import type { ChartSegment, RideState } from "../lib/ride";

  let menuOpen = $state(false);
  let now = $state(Date.now());

  const info = $derived(session.info);
  const st = $derived(session.state);
  const status = $derived(st?.status ?? "ready");
  const running = $derived(status === "running");
  const freeMode = $derived(st ? st.mode !== "erg" : info ? isOpenEnded(info.segments) : false);
  const openEnded = $derived(info ? isOpenEnded(info.segments) : false);
  const tt = $derived(timeTile(st, openEnded, info?.durationS ?? 0));
  const seg = $derived<ChartSegment | null>(info?.segments[st?.segmentIndex ?? (status === "ready" ? 0 : -1)] ?? null);

  const power = $derived.by(() => {
    void now;
    void devices.data;
    return smoothedPower();
  });
  const target = $derived(st?.targetPowerW ?? null);
  const gap = $derived(powerGap(power, target));
  const zone = $derived(power != null && info && info.ftpW > 0 ? zoneIndex(power / info.ftpW) : null);
  const groups = $derived(groupSteps(info?.steps ?? []));
  /** "2 of 4" of the current step. */
  const rep = $derived.by(() => {
    const i = st?.segmentIndex ?? 0;
    const g = groups.find((x) => i >= x.start && i < x.start + x.length);
    return (info && g && groupRows(info.steps, g, i).find((x) => x.state === "now")?.rep) || null;
  });
  const cadenceVs = $derived(vsTarget(devices.data.cadenceRpm, st?.targetCadenceRpm ?? null, 5));

  function statusText(s: RideState | null): { text: string; tone: "ok" | "warn" | "muted" | "accent" } {
    if (!s || s.status === "ready") return { text: "Ready, press A or start pedaling", tone: "accent" };
    if (s.status === "paused")
      return session.continued ? { text: "Continued, press A or start pedaling", tone: "accent" } : { text: "Paused", tone: "warn" };
    if (s.status === "autoPaused") return { text: "Auto-paused, pedal to resume", tone: "warn" };
    if (s.status === "finished") return { text: "Finished", tone: "ok" };
    if (s.guard === "softStart") return { text: "Soft start", tone: "accent" };
    if (s.guard === "stall") return { text: "Stall guard, spin up", tone: "warn" };
    if (s.guard === "ramp") return { text: "Ramping up", tone: "accent" };
    if (openEnded) return devices.trainer.connected ? { text: "Connected", tone: "ok" } : { text: "No trainer", tone: "warn" };
    return { text: s.mode === "erg" ? "ERG" : s.mode === "virtualGears" ? "Virtual gears" : "Free ride", tone: "ok" };
  }
  const chip = $derived(statusText(st));

  const segColor = $derived(seg ? zoneColor(seg.powerStart == null ? null : (seg.powerStart + (seg.powerEnd ?? seg.powerStart)) / 2) : "var(--primary)");
  const segLeft = $derived(st?.segmentRemainingS ?? seg?.durationS ?? 0);
  const segDone = $derived(seg?.durationS ? Math.min(1, Math.max(0, 1 - segLeft / seg.durationS)) : 0);
  const timeText = $derived(clock(segLeft));
  /** The two steps after this one. */
  const next = $derived.by(() => {
    const i = st?.segmentIndex ?? 0;
    return (info?.steps ?? []).slice(i + 1, i + 3).map((step, k) => {
      const at = info!.segments[i + 1 + k];
      return { target: stepTarget(step, info!.ftpW, st?.intensityPct ?? 100), name: at ? blockName(at) : "", length: stepLength(step.durationS), color: stepColor(step) };
    });
  });
  /** Only for a rider who pairs a strap here: the watch has its own. */
  const hr = $derived(currentHr(now));

  // Controller skips need a double press (D-52); `armed` drives the in-button cue.
  const confirm = createConfirm<Action>();
  let armed = $state<Action | null>(null);
  let armTimer: ReturnType<typeof setTimeout> | undefined;
  function disarm() {
    confirm.disarm();
    armed = null;
    clearTimeout(armTimer);
  }

  function rideHandle(a: Action, source: Source = "touch"): boolean {
    if (source === "controller" && (a === "skipForward" || a === "skipBack") && !menuOpen) {
      if (!confirm.press(a)) {
        armed = a;
        clearTimeout(armTimer);
        armTimer = setTimeout(disarm, CONFIRM_WINDOW_MS);
        return true;
      }
      disarm();
    } else if (armed) disarm();
    if (a === "menu") {
      if (menuOpen) closeMenu();
      else openMenu();
      return true;
    }
    if (menuOpen) return true; // the menu is modal: no ride command behind it
    const c = RIDE_COMMANDS[a];
    if (!c) return false;
    send(c);
    return true;
  }

  // Menu: an index over its buttons, the highlighted one has the focus. Fixed mapping:
  // D-pad up/down and the shift buttons move, A selects, B closes (the remapped menu button too).
  let menuEl = $state<HTMLElement | null>(null);
  let menuIdx = 0;
  const menuButtons = () => [...(menuEl?.querySelectorAll<HTMLButtonElement>("button") ?? [])];

  function menuMove(d: 1 | -1) {
    const items = menuButtons();
    if (!items.length) return;
    menuIdx = (menuIdx + d + items.length) % items.length;
    items[menuIdx].focus();
  }
  function menuSelect() {
    const items = menuButtons();
    (items[menuIdx] ?? items[0])?.click();
  }

  /** Menu-only controller buttons; the others are ignored while the menu is open. */
  function menuButton(b: Button): boolean {
    if (!menuOpen) return false;
    if (b === "up" || b === "shiftUp") menuMove(-1);
    else if (b === "down" || b === "shiftDown") menuMove(1);
    else if (b === "a") menuSelect();
    else if (b === "b") closeMenu();
    else return false; // anything else (incl. the remapped menu button) goes to rideHandle
    return true;
  }
  function menuKey(e: KeyboardEvent): boolean {
    if (!menuOpen) return false;
    if (e.key === "ArrowUp") menuMove(-1);
    else if (e.key === "ArrowDown") menuMove(1);
    else if (e.key === "Enter" || e.key === " ") menuSelect();
    else if (e.key === "Escape") closeMenu();
    else return false;
    return true;
  }

  async function openMenu() {
    if (menuOpen) return;
    menuOpen = true;
    disarm();
    menuIdx = 0;
    await tick();
    menuButtons()[0]?.focus();
  }
  function closeMenu() {
    menuOpen = false;
    (document.activeElement as HTMLElement | null)?.blur();
  }
  async function menuEnd() {
    closeMenu();
    await endRide();
  }

  onMount(() => {
    if (!session.info) leave();
    const t = setInterval(() => (now = Date.now()), 500);
    const remove = pushLayer({ handle: rideHandle, button: menuButton, key: menuKey });
    return () => {
      clearInterval(t);
      clearTimeout(armTimer);
      remove();
    };
  });

  const act = (a: Action) => () => dispatch(a, "touch");
</script>

{#if info}
  <div class="ride" class:open={openEnded}>
    <header>
      <div class="name">
        <h1>{info.name || (openEnded ? "Free ride" : "Workout")}</h1>
        {#if !openEnded}<span class="left">{clock(st?.workoutRemainingS ?? info.durationS)} left</span>{/if}
      </div>
      <span class="chip {chip.tone}" role="status">{chip.text}</span>
      <button class="end" onclick={act("menu")} aria-label="Ride menu, end ride" aria-haspopup="dialog"><Icon name="stop" size={22} /><ButtonHint action="menu" /></button>
    </header>

    {#if session.error}<p class="error">{session.error}</p>{/if}

    <div class="main">
      {#if !openEnded}
        <div class="dialbox">
          <IntervalDial label={seg ? blockName(seg) : "Ready"} remainingS={st?.segmentRemainingS ?? null} durationS={seg?.durationS ?? 0} color={segColor} {rep} />
        </div>
        <section class="step" aria-label="Step" style:--zone={segColor}>
          <i class="fill" style:width="{segDone * 100}%"></i>
          <div class="row"><span>{seg ? blockName(seg) : "Ready"}</span>{#if rep}<span>{rep.index} of {rep.count}</span>{/if}</div>
          <div class="big" class:long={timeText.length > 5}><b>{timeText}</b></div>
          <div class="then">{next[0] ? `Next: ${next[0].target}, ${next[0].length}` : "Last step"}</div>
        </section>
      {/if}

      <section class="power {gap?.state ?? ''}" aria-label="Power">
        <div class="row">
          <span class="label">Power</span>
          {#if target != null}<span>Target {target} W</span>
          {:else if zone != null}<span class="zone"><i style:background={ZONES[zone].color}></i>{ZONES[zone].label}</span>{/if}
        </div>
        <div class="big"><b>{num(power)}</b><span>{gap && gap.state !== "on" ? `W, ${gap.text}` : "W"}</span></div>
        {#if gap}
          <div class="gauge" aria-hidden="true">
            <i class="band" style:left="{50 - gap.band}%" style:width="{2 * gap.band}%"></i>
            <i class="mark" style:left="{gap.pos}%"></i>
          </div>
        {:else}
          <div class="zones" aria-hidden="true">{#each ZONES as z, i (z.name)}<i style:background={i === zone ? z.color : null}></i>{/each}</div>
        {/if}
      </section>

      {#if openEnded}
        <section class="gear" aria-label="Gear">
          <div class="row"><span>Gear</span><span class="soft">{st?.virtualShifting ? `of ${st.gearCount}` : "Real gears"}</span></div>
          <div class="big"><b>{st?.virtualShifting ? st.gear : "Flat"}</b></div>
          {#if st?.virtualShifting}
            <div class="gears" aria-hidden="true">
              {#each { length: st.gearCount } as _, i (i)}<i class:done={i + 1 < st.gear} class:now={i + 1 === st.gear} style:height="{25 + (75 * (i + 1)) / st.gearCount}%"></i>{/each}
            </div>
          {/if}
        </section>
      {/if}

      <section class="tiles" aria-label="Ride data">
        <div class="tile {cadenceVs ?? ''}">
          <span class="label">Cadence{#if st?.targetCadenceRpm}<span>target {st.targetCadenceRpm}</span>{/if}</span>
          <span class="val"><b>{num(devices.data.cadenceRpm)}</b> rpm</span>
        </div>
        <div class="tile">
          <span class="label">{tt.label}{#if !openEnded}<span class="hints"><ButtonHint action="seekBack" /><ButtonHint action="seekForward" /></span>{/if}</span>
          <span class="val"><b>{tt.value}</b></span>
        </div>
        {#if freeMode && (openEnded || st?.virtualShifting)}
          <div class="tile">
            <span class="label">Speed</span>
            <span class="val"><b>{speed(st?.virtualSpeedKmh ?? null, settings.prefs.units)}</b> {speedUnit(settings.prefs.units)}</span>
          </div>
        {/if}
        {#if hr != null}
          <div class="tile">
            <span class="label">Heart rate</span>
            <span class="val"><b>{num(hr)}</b> bpm</span>
          </div>
        {/if}
      </section>

      {#if !openEnded}
        <ol class="next" aria-label="Next steps">
          {#each next as n, i (i)}<li><i style:background={n.color}></i><b>{n.target}</b><span>{n.name}</span><span class="len">{n.length}</span></li>
          {:else}<li><b>Last step</b></li>{/each}
        </ol>
        <StepList steps={info.steps} segments={info.segments} index={st?.segmentIndex ?? null} ftpW={info.ftpW} intensityPct={st?.intensityPct ?? 100} />
      {/if}
    </div>

    <section class="chart" aria-label="Power chart">
      <WorkoutChart {info} elapsedS={st?.elapsedS ?? 0} trace={session.trace} />
    </section>

    <section class="controls" aria-label="Controls">
      <div class="dose">
        {#if freeMode}
          <button onclick={act("shiftDown")} aria-label="Easier gear">Easier<ButtonHint action="shiftDown" /></button>
          <span><b>{st?.virtualShifting ? st.gear : "Real gears"}</b>{#if st?.virtualShifting}Gear{/if}</span>
          <button onclick={act("shiftUp")} aria-label="Harder gear">Harder<ButtonHint action="shiftUp" /></button>
        {:else}
          <button onclick={act("intensityDown")} aria-label="Easier">−{intensityStep()} %<ButtonHint action="intensityDown" /></button>
          <span class:changed={(st?.intensityPct ?? 100) !== 100}><b>{st?.intensityPct ?? 100} %</b>Intensity</span>
          <button onclick={act("intensityUp")} aria-label="Harder">+{intensityStep()} %<ButtonHint action="intensityUp" /></button>
        {/if}
      </div>
      <div class="go">
        {#if !openEnded}<button class:armed={armed === "skipBack"} onclick={act("skipBack")} aria-label="Skip back"><Icon name="prev" size={26} />{#if armed === "skipBack"}Again?{:else}<ButtonHint action="skipBack" />{/if}</button>{/if}
        <button class="play" onclick={act("playPause")}>
          <Icon name={running ? "pause" : "play"} size={28} />{running ? "Pause" : status === "ready" ? "Start" : "Resume"}<ButtonHint action="playPause" />
        </button>
        {#if !openEnded}<button class:armed={armed === "skipForward"} onclick={act("skipForward")} aria-label="Skip forward"><Icon name="next" size={26} />{#if armed === "skipForward"}Again?{:else}<ButtonHint action="skipForward" />{/if}</button>{/if}
      </div>
    </section>

    <div class="toasts" aria-live="polite">
      {#each session.toasts as t (t.id)}
        <div class="toast">{t.message}</div>
      {/each}
    </div>

    {#if menuOpen}
      <div class="overlay" role="presentation" onclick={(e) => e.target === e.currentTarget && closeMenu()}>
        <div class="menu card" role="dialog" aria-label="Ride menu" bind:this={menuEl}
          onfocusin={(e) => { const i = menuButtons().indexOf(e.target as HTMLButtonElement); if (i >= 0) menuIdx = i; }}>
          <h2>{status === "running" ? "Ride in progress" : "Ride paused"}</h2>
          <button class="primary" onclick={closeMenu}>Back to ride</button>
          {#if running}<button onclick={() => { send("pause"); closeMenu(); }}>Pause</button>{/if}
          {#if freeMode}
            <button onclick={() => send({ setVirtualShifting: !st?.virtualShifting })}>
              Virtual gears: {st?.virtualShifting ? "on" : "off"}
            </button>
          {/if}
          <button class="danger" onclick={menuEnd}>{status === "ready" ? "Leave" : "End ride"}</button>
          <p class="muted small menuhint">
            {#if devices.controller.connected}
              <ButtonGlyph button="up" /><ButtonGlyph button="down" /> move
              <ButtonGlyph button="a" /> select <ButtonGlyph button="b" /> close
            {:else}
              <span class="keys">Up/down: move, Enter: select, Esc: close</span>
            {/if}
          </p>
        </div>
      </div>
    {/if}
  </div>
{/if}

<style>
  .ride {
    height: 100vh; height: 100dvh; position: relative; display: flex; flex-direction: column; gap: 10px;
    padding: max(12px, var(--safe-t)) max(16px, env(safe-area-inset-right)) max(14px, var(--safe-b)) max(16px, env(safe-area-inset-left));
    font-variant-numeric: tabular-nums;
  }
  header { flex: none; display: flex; align-items: center; gap: 12px; }
  .name { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 14px; }
  h1 { min-width: 0; margin: 0; font-size: 1.12rem; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .left { flex: none; color: var(--muted); font-weight: 500; }
  .chip { padding: 7px 14px; border-radius: 17px; background: var(--secondary-container); color: var(--on-secondary-container); font-size: 0.88rem; line-height: 20px; font-weight: 600; }
  .chip.warn { background: var(--low); color: var(--warn); }
  .chip.accent { background: var(--primary-container); color: var(--on-primary-container); }
  .end { flex: none; display: flex; align-items: center; justify-content: center; gap: 6px; min-width: 48px; height: 48px; padding: 0 12px; }
  .error { margin: 0; }
  .label { color: var(--muted); }

  .main { flex: 1; min-height: 0; display: flex; gap: 10px; }
  .dialbox, .next, .main > :global(.steps) { display: none; }

  /* The numbers scale with their card. */
  .step, .power, .gear { flex: 1; container-type: size; min-width: 0; min-height: 0; border-radius: 28px; padding: 12px 20px 16px; display: flex; flex-direction: column; justify-content: space-between; overflow: hidden; }
  .power { background: var(--mid); }
  .gear { background: var(--primary-container); color: var(--on-primary-container); }
  .step { position: relative; background: color-mix(in srgb, var(--zone) 20%, var(--low)); }
  .step > * { position: relative; }
  .fill { position: absolute; inset: 0 auto 0 0; background: color-mix(in srgb, var(--zone) 46%, var(--low)); }
  .then { font-weight: 500; white-space: nowrap; }
  .row { display: flex; justify-content: space-between; gap: 12px; font-weight: 600; white-space: nowrap; }
  .soft { opacity: 0.8; }
  .zone { display: flex; align-items: center; gap: 10px; }
  .zone i { width: 12px; height: 12px; border-radius: 50%; filter: var(--zone-filter); }
  .big { display: flex; align-items: baseline; gap: 8px; white-space: nowrap; }
  .big b { font-size: clamp(2.4rem, min(58cqh, 34cqw), 15rem); line-height: 1; font-weight: 800; letter-spacing: -0.04em; }
  .big.long b { font-size: clamp(2.4rem, min(58cqh, 24cqw), 15rem); }
  .big span { font-size: 1.06rem; font-weight: 600; color: var(--muted); }
  .under .big b, .under .big span { color: var(--warn); }
  .over .big b, .over .big span { color: var(--bad); }

  .gauge { flex: none; position: relative; height: 10px; border-radius: 5px; background: var(--highest); }
  .gauge i { position: absolute; }
  .band { height: 10px; border-radius: 5px; background: color-mix(in srgb, var(--primary) 45%, var(--highest)); }
  .mark { top: -5px; width: 8px; height: 20px; margin-left: -4px; border-radius: 4px; background: var(--now); }
  .zones { flex: none; display: flex; gap: 3px; }
  .zones i { flex: 1; height: 10px; border-radius: 5px; background: var(--highest); filter: var(--zone-filter); }
  .gears { flex: 0 1 24cqh; min-height: 0; display: flex; align-items: flex-end; gap: 3px; }
  .gears i { flex: 1; border-radius: 3px; background: color-mix(in srgb, currentColor 22%, transparent); }
  .gears .done { background: var(--primary); }
  .gears .now { background: var(--now); }

  .tiles { flex: 0 0 clamp(132px, 17vw, 220px); display: flex; flex-direction: column; gap: 3px; }
  .tile { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; justify-content: center; padding: 6px 16px; border-radius: 8px; background: var(--low); white-space: nowrap; overflow: hidden; }
  .tile:first-child { border-radius: 24px 24px 8px 8px; }
  .tile:last-child { border-radius: 8px 8px 24px 24px; }
  .tile .label { display: flex; align-items: center; justify-content: space-between; gap: 6px; font-size: 0.82rem; }
  .hints { display: flex; gap: 3px; }
  .val { color: var(--muted); font-size: 0.82rem; }
  .val b { font-size: 1.6rem; line-height: 1.15; font-weight: 700; letter-spacing: -0.02em; color: var(--text); }
  .tile.low b { color: var(--warn); }
  .tile.high b { color: var(--bad); }

  .chart { flex: none; height: clamp(44px, 13dvh, 122px); }

  .controls { flex: none; display: flex; gap: 14px; }
  .controls button { display: flex; align-items: center; justify-content: center; gap: 8px; height: clamp(58px, 9dvh, 80px); padding: 0; border-radius: 40px; border-width: 2px; font-weight: 600; white-space: nowrap; }
  .dose { flex: 0 1 340px; display: flex; align-items: center; border-radius: 40px; background: var(--low); }
  .dose button { flex: 0 0 34%; font-size: 1.12rem; }
  .dose > span { flex: 1; text-align: center; color: var(--muted); font-size: 0.8rem; line-height: 1.25; }
  .dose b { display: block; color: var(--text); font-size: 1.12rem; }
  .dose .changed b { color: var(--primary); }
  .go { flex: 1; display: flex; gap: 6px; }
  .go button { flex: 0 0 23%; }
  .go .play { flex: 1; font-size: 1.12rem; background: var(--primary); color: var(--on-primary); }
  .controls button.armed { border-color: var(--primary); animation: armed-pulse 0.7s ease-in-out infinite alternate; }
  @keyframes armed-pulse { to { box-shadow: 0 0 0 3px color-mix(in srgb, var(--primary) 45%, transparent); } }
  @media (prefers-reduced-motion: reduce) { .controls button.armed { animation: none; box-shadow: 0 0 0 3px var(--primary); } }

  @media (orientation: portrait) {
    .name { flex-direction: column; gap: 0; }
    h1 { max-width: 100%; }
    .main { flex-direction: column; }
    .step { display: none; }
    .dialbox { display: block; flex: none; align-self: center; width: min(27dvh, 78vw); }
    .tiles { flex: none; flex-direction: row; }
    .tile { min-height: 70px; }
    .tile:first-child { border-radius: 24px 8px 8px 24px; }
    .tile:last-child { border-radius: 8px 24px 24px 8px; }
    .next { flex: none; display: grid; gap: 3px; margin: 0; padding: 0; list-style: none; }
    .next li { display: flex; align-items: center; gap: 12px; min-height: 44px; padding: 0 18px 0 14px; border-radius: 8px; background: var(--low); }
    .next li:first-child { border-top-left-radius: 22px; border-top-right-radius: 22px; }
    .next li:last-child { border-bottom-left-radius: 22px; border-bottom-right-radius: 22px; }
    .next i { flex: none; width: 7px; height: 22px; border-radius: 4px; filter: var(--zone-filter); }
    .next span { color: var(--muted); }
    .next .len { margin-left: auto; color: var(--text); font-weight: 600; }
    .chart { height: clamp(44px, 7dvh, 122px); }
    .controls { flex-direction: column; gap: 8px; }
    .dose { flex: none; }
    .dose button { height: 58px; }
    .go button { height: clamp(64px, 8dvh, 84px); }
  }
  /* A tablet or a computer has room for the whole list. */
  @media (orientation: landscape) and (min-height: 600px) {
    .ride { padding: 20px 32px; gap: 16px; }
    h1 { font-size: 1.5rem; }
    .main { gap: 14px; }
    .main > :global(.steps) { display: block; flex: 0 0 clamp(205px, 18vw, 260px); }
    .row { font-size: 1.12rem; }
    .val b { font-size: 2.2rem; }
  }

  .toasts {
    position: absolute; z-index: 5; top: 4rem; left: 50%; transform: translateX(-50%);
    display: flex; flex-direction: column; gap: 0.5rem; align-items: center; pointer-events: none;
    width: min(90%, 44rem);
  }
  .toast {
    background: var(--primary-container); color: var(--on-primary-container);
    padding: 0.9rem 1.6rem; border-radius: 28px; font-size: 1.25rem; font-weight: 600; text-align: center;
    box-shadow: 0 8px 30px rgb(0 0 0 / 0.35); animation: drop 0.25s ease-out;
  }
  @keyframes drop { from { transform: translateY(-10px); opacity: 0; } }

  .overlay { position: absolute; z-index: 10; inset: 0; background: rgb(0 0 0 / 0.55); display: grid; place-items: center; }
  .menu { display: flex; flex-direction: column; gap: 0.6rem; width: min(24rem, 90vw); max-height: 100%; padding: 28px; overflow-y: auto; border-radius: 36px; }
  .menu h2 { margin: 0 0 0.5rem; font-size: 1.4rem; }
  .menu button { min-height: 64px; border-radius: 32px; font-size: 1.12rem; }
  .menu button:focus { outline: 3px solid var(--now); outline-offset: 3px; }
  .danger { color: var(--bad); }
  .small { font-size: 0.8rem; margin: 0.4rem 0 0; text-align: center; }
  .menuhint { display: flex; align-items: center; justify-content: center; gap: 0.3rem; flex-wrap: wrap; }

  @media (hover: none) { .keys { display: none; } }
  @media (max-height: 500px) { .menu { padding: 16px 28px; } .menu button { min-height: 52px; } }
</style>
