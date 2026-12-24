<script lang="ts">
  // Strength (D-63): what the rider can train with, and where they stand on every movement. The
  // equipment is saved at each change; the plan follows, and shows the exercises it gives.
  import { onDestroy, onMount } from "svelte";
  import Disclosure from "../lib/Disclosure.svelte";
  import ExerciseSheet from "../lib/ExerciseSheet.svelte";
  import Figure from "../lib/Figure.svelte";
  import Icon from "../lib/Icon.svelte";
  import PageHead from "../lib/PageHead.svelte";
  import Toggle from "../lib/Toggle.svelte";
  import { BAR_MAX, BAR_MIN, DEFAULT_EQUIPMENT, equipmentText, parseWeight, toggleWeight, weightChoices, type Equipment, type WeightKind } from "../lib/equipment";
  import { planAdapt } from "../lib/plan";
  import { doseLine, kg, nextLine, strengthOverview, type Movement, type StrengthSession } from "../lib/strength";
  import { back } from "../lib/stores/router.svelte";
  import { saveTraining, settings } from "../lib/stores/settings.svelte";

  const gear = $derived(settings.training.equipment ?? DEFAULT_EQUIPMENT);
  let moves = $state<Movement[]>([]);
  let error = $state<string | null>(null);
  /** Known already when the page opened: folded, the progress comes first. */
  const known = !!settings.training.equipment;
  /** The weights shown though none is picked yet. */
  let opened = $state<Record<WeightKind, boolean>>({ dumbbells: false, kettlebells: false });
  let typed = $state<Record<WeightKind, string>>({ dumbbells: "", kettlebells: "" });
  let shown = $state<number | null>(null);

  const load = async () => {
    try {
      moves = await strengthOverview();
      error = null;
    } catch (e) {
      error = String(e);
    }
  };
  onMount(load);

  // The plan is laid out again once the rider stops picking.
  let timer: ReturnType<typeof setTimeout> | null = null;
  function adaptSoon() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      void planAdapt();
    }, 1500);
  }
  onDestroy(() => {
    if (!timer) return;
    clearTimeout(timer);
    void planAdapt();
  });

  async function set(patch: Partial<Equipment>) {
    try {
      await saveTraining({ ...settings.training, equipment: { ...gear, ...patch } });
      await load();
      adaptSoon();
    } catch (e) {
      error = `Not saved: ${e}`;
    }
  }
  function toggleKind(k: WeightKind, on: boolean) {
    opened[k] = on;
    if (!on && gear[k].length) void set({ [k]: [] });
  }
  function addTyped(k: WeightKind) {
    const v = parseWeight(typed[k]);
    if (v == null) return;
    typed[k] = "";
    if (!gear[k].includes(v)) void set({ [k]: toggleWeight(gear[k], v) });
  }
  function setBar(end: "from" | "to", input: HTMLInputElement) {
    const b = gear.barbell;
    if (!b) return;
    const v = Math.min(BAR_MAX, Math.max(BAR_MIN, input.valueAsNumber || b[end]));
    const next = { ...b, [end]: v };
    if (next.to < next.from) next[end === "from" ? "to" : "from"] = v;
    input.value = String(next[end]);
    void set({ barbell: next });
  }

  const KINDS: { kind: WeightKind; label: string; one: string }[] = [
    { kind: "dumbbells", label: "Dumbbells", one: "One is enough" },
    { kind: "kettlebells", label: "Kettlebells", one: "Used like a dumbbell, and for swings" },
  ];
  const GROUPS: { session: StrengthSession; title: string }[] = [
    { session: "legs", title: "Legs" }, { session: "coreA", title: "Core A" }, { session: "coreB", title: "Core B" },
  ];
</script>

{#snippet equipment()}
    <div class="rows">
      <Toggle label="Pull-up bar" checked={gear.pullUpBar} onchange={(v) => set({ pullUpBar: v })} />
      <Toggle label="Bench or chair" hint="Stable, for your feet or to step on" checked={gear.bench} onchange={(v) => set({ bench: v })} />
      <Toggle label="Elastic bands" checked={gear.band} onchange={(v) => set({ band: v })} />
      {#each KINDS as k (k.kind)}
        {@const on = opened[k.kind] || gear[k.kind].length > 0}
        <div class="item">
          <Toggle label={k.label} hint={on && !gear[k.kind].length ? "Pick the weights you have" : k.one} checked={on} onchange={(v) => toggleKind(k.kind, v)} />
          {#if on}
            <div class="chips" role="group" aria-label="{k.label}, in kg">
              {#each weightChoices(k.kind, gear[k.kind]) as w (w)}
                <button aria-pressed={gear[k.kind].includes(w)} class:on={gear[k.kind].includes(w)} onclick={() => set({ [k.kind]: toggleWeight(gear[k.kind], w) })}>{w}</button>
              {/each}
              <form onsubmit={(e) => { e.preventDefault(); addTyped(k.kind); }}>
                <input inputmode="decimal" placeholder="Other" aria-label="Another weight in kg" bind:value={typed[k.kind]} onblur={() => addTyped(k.kind)} />
                <span class="muted">kg</span>
              </form>
            </div>
          {/if}
        </div>
      {/each}
      <div class="item">
        <Toggle label="Barbell" hint="With its plates" checked={!!gear.barbell} onchange={(v) => set({ barbell: v ? { from: 20, to: 60 } : null, rack: v && gear.rack })} />
        {#if gear.barbell}
          <div class="bar">
            <label>Lightest<input type="number" min={BAR_MIN} max={BAR_MAX} value={gear.barbell.from} onchange={(e) => setBar("from", e.currentTarget)} /></label>
            <label>Heaviest<input type="number" min={BAR_MIN} max={BAR_MAX} value={gear.barbell.to} onchange={(e) => setBar("to", e.currentTarget)} /></label>
            <span class="muted">kg, bar included</span>
          </div>
        {/if}
      </div>
      {#if gear.barbell}<Toggle label="Squat rack" hint="To squat with the bar on your back" checked={gear.rack} onchange={(v) => set({ rack: v })} />{/if}
    </div>
{/snippet}

{#snippet move(m: Movement, i: number)}
      <button class="move" onclick={() => (shown = i)}>
        <span class="fig"><Figure exercise={m.now.exercise} /></span>
        <span class="what">
          <small class="muted">{m.title}</small>
          <b>{m.now.label}</b>
          <span class="muted">{doseLine(m.now)}</span>
          <span class="steps" role="img" aria-label="Step {m.at + 1} of {m.rungs.length}">{#each m.rungs as _, r (r)}<i class:done={r < m.at} class:now={r === m.at}></i>{/each}</span>
          <span class="next">{nextLine(m)}</span>
        </span>
        <Icon name="chevron" size={18} />
      </button>
{/snippet}

<PageHead title="Strength" onback={() => back()} />
{#if error}<p class="error" role="alert">{error}</p>{/if}

<div class="cols">
  <section>
    {#if known}
      <div class="fold"><Disclosure title="Your equipment" summary={equipmentText(gear)} id="equipment">{@render equipment()}</Disclosure></div>
    {:else}
      <h2>What do you have?</h2>
      <p class="muted">The exercises follow it. {settings.training.equipment ? "Each change is saved." : "Until you choose, the plan counts on a pull-up bar and a chair."}</p>
      {@render equipment()}
      {#if !settings.training.equipment}<button class="primary all" onclick={() => set({})}>That's what I have</button>{/if}
    {/if}
  </section>

  <section>
    <h2>Where you are</h2>
    <p class="muted">More reps first, then a heavier weight or a harder exercise. Say "Too easy" or "Too hard" on a done session to move faster or slower.</p>
    {#each GROUPS as g (g.session)}
      <h3>{g.title}</h3>
      <div class="rows">
        {#each moves as m, i (i)}
          {#if m.session === g.session && m.current}{@render move(m, i)}{/if}
        {/each}
      </div>
    {/each}
    {#if moves.some((m) => !m.current)}
      <div class="fold later">
        <Disclosure title="In another block" summary="Some exercises take turns, after each recovery week" id="later">
          <div class="rows inner">{#each moves as m, i (i)}{#if !m.current}{@render move(m, i)}{/if}{/each}</div>
        </Disclosure>
      </div>
    {/if}
  </section>
</div>

{#if shown != null}
  {@const m = moves[shown]}
  <ExerciseSheet exercises={moves.map((x) => x.now)} bind:index={shown} onclose={() => (shown = null)}>
    <ol class="ladder">
      {#each m.rungs as r, i (i)}
        <li class:done={i < m.at} class:now={i === m.at}>{r.label}{r.loadG ? `, ${kg(r.loadG)}` : ""}</li>
      {/each}
    </ol>
  </ExerciseSheet>
{/if}

<style>
  .cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 380px), 1fr)); gap: 32px; max-width: 1240px; align-items: start; }
  h2 { margin: 0; font-size: 1.3rem; }
  h3 { margin: 20px 0 8px; font-size: 1.05rem; }
  section > p { margin: 4px 0 14px; font-size: 0.94rem; }
  .rows { display: grid; gap: 3px; }
  .rows > :global(*) { margin: 0; padding: 12px 20px; border-radius: 8px; background: var(--low); min-height: 64px; box-sizing: border-box; }
  .rows > :global(:first-child) { border-top-left-radius: 24px; border-top-right-radius: 24px; }
  .rows > :global(:last-child) { border-bottom-left-radius: 24px; border-bottom-right-radius: 24px; }
  .fold { padding: 4px 16px; border-radius: 24px; background: var(--low); }
  .fold .rows > :global(*) { background: var(--mid); }
  .later { margin-top: 20px; }
  .all { width: 100%; min-height: 52px; margin-top: 12px; }
  .item > :global(.toggle) { padding: 0; }
  .chips { display: grid; grid-template-columns: repeat(auto-fill, minmax(52px, 1fr)); gap: 6px; margin: 12px 0 4px; }
  .chips button { min-height: 48px; padding: 0; background: var(--high); color: var(--muted); font-variant-numeric: tabular-nums; }
  .chips button.on { background: var(--primary-container); color: var(--on-primary-container); font-weight: 600; }
  .chips form { grid-column: span 2; display: flex; align-items: center; gap: 8px; }
  .chips input { flex: 1; min-width: 0; min-height: 48px; box-sizing: border-box; }
  .bar { display: flex; flex-wrap: wrap; align-items: end; gap: 12px; margin: 12px 0 4px; }
  .bar label { display: grid; gap: 4px; font-size: 0.86rem; color: var(--muted); }
  .bar input { width: 6.5rem; }
  .bar span { padding-bottom: 12px; font-size: 0.9rem; }
  .move { display: flex; align-items: center; gap: 14px; width: 100%; text-align: left; font-weight: 400; color: var(--text); }
  .fig { flex: none; width: 72px; height: 72px; }
  .what { flex: 1; min-width: 0; display: grid; gap: 2px; font-size: 0.92rem; }
  .what b { font-size: 1.02rem; font-weight: 600; }
  .what small { font-size: 0.82rem; }
  .steps { display: flex; gap: 3px; margin: 5px 0 3px; }
  .steps i { flex: 1; max-width: 28px; height: 5px; border-radius: 3px; background: var(--highest); }
  .steps i.done { background: var(--primary); }
  .steps i.now { background: var(--now); }
  .next { font-size: 0.88rem; }
  .ladder { display: grid; gap: 3px; margin: 0 0 20px; padding: 0; list-style: none; text-align: left; }
  .ladder li { padding: 10px 18px; border-radius: 8px; background: var(--high); color: var(--muted); }
  .ladder li:first-child { border-top-left-radius: 18px; border-top-right-radius: 18px; }
  .ladder li:last-child { border-bottom-left-radius: 18px; border-bottom-right-radius: 18px; }
  .ladder .done { color: var(--on-primary-container); background: var(--primary-container); }
  .ladder .now { color: var(--text); font-weight: 600; box-shadow: inset 0 0 0 2px var(--now); }
</style>
