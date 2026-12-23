<script lang="ts">
  // Blocks mode of the workout editor: the blocks as a short list, and the fields of the chosen one
  // beside it. Drag the handle to reorder (touch, mouse, or up and down on the focused handle);
  // the buttons under the list add a block at the end.
  import { tick } from "svelte";
  import type { Block, RampRole } from "./library";
  import Icon from "./Icon.svelte";
  import Segmented from "./Segmented.svelte";
  import Stepper from "./Stepper.svelte";
  import { zoneColor, MAX_EFFORT_LEVEL } from "./chart";
  import {
    BLOCK_TYPES, blockDuration, blockSummary, blockTypeLabel, clamp, dropIndex, duplicateRow, formatDuration, moveItem,
    newBlock, newRow, parseDuration, pct, removeAt, stepDuration, stepGrid, watts, type BlockType, type Row,
  } from "./editorModel";

  let { rows, ftpW, onchange }: { rows: Row[]; ftpW: number; onchange: (rows: Row[]) => void } = $props();

  const ROLES: { value: RampRole; label: string }[] = [
    { value: "ramp", label: "Ramp" },
    { value: "warmup", label: "Warm-up" },
    { value: "cooldown", label: "Cool-down" },
  ];
  const POWER_STEP = 5;

  let list: HTMLElement | undefined = $state();

  function set(i: number, patch: Record<string, unknown>) {
    const next = [...rows];
    next[i] = { ...next[i], block: { ...next[i].block, ...patch } as Block };
    onchange(next);
  }

  /** The block whose fields show: the first until one is chosen. */
  let chosen = $state<number | null>(null);
  const at = $derived(Math.max(0, rows.findIndex((r) => r.key === chosen)));
  const row = $derived(rows[at]);

  /** Up and down on the focused handle. */
  function nudge(e: KeyboardEvent, i: number) {
    const d = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
    if (!d) return;
    e.preventDefault();
    const { key } = rows[i];
    onchange(moveItem(rows, i, i + d));
    tick().then(() => list?.querySelector<HTMLElement>(`[data-key="${key}"] .handle`)?.focus());
  }
  function dup() {
    const next = duplicateRow(rows, at);
    chosen = next[at + 1].key;
    onchange(next);
  }
  function del() {
    chosen = (rows[at + 1] ?? rows[at - 1])?.key ?? null;
    onchange(removeAt(rows, at));
  }
  function add(type: BlockType) {
    const r = newRow(newBlock(type));
    chosen = r.key;
    onchange([...rows, r]);
    tick().then(() => list?.querySelector(`[data-key="${r.key}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  // ---- steppers ----
  const durStep = (s: number, dir: 1 | -1, min = 1) => stepDuration(s, dir, min);
  const pctStep = (f: number, dir: 1 | -1) => stepGrid(pct(f), dir, POWER_STEP, 0, 500) / 100;
  const setDur = (v: number, min = 1) => clamp(Math.round(v), min, 86400);
  const setPct = (v: number) => clamp(Math.round(v), 0, 500) / 100;
  const W = (f: number) => (ftpW > 0 ? `${watts(f, ftpW)} W` : "");

  function color(b: Block): string {
    switch (b.type) {
      case "steady": return zoneColor(b.power);
      case "ramp": return zoneColor(Math.max(b.power_start, b.power_end));
      case "intervals": return zoneColor(b.on_power);
      case "free_ride": return zoneColor(null);
      case "max_effort": return zoneColor(MAX_EFFORT_LEVEL);
    }
  }


  // ---- drag and drop (pointer events: works with touch, unlike HTML5 DnD) ----
  let drag = $state<{ from: number; startY: number; dy: number; to: number } | null>(null);

  function rects() {
    return [...(list?.querySelectorAll<HTMLElement>("[data-key]") ?? [])].map((el) => el.getBoundingClientRect());
  }
  function dragStart(e: PointerEvent, i: number) {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag = { from: i, startY: e.clientY, dy: 0, to: i };
  }
  function dragMove(e: PointerEvent) {
    if (!drag) return;
    drag = { ...drag, dy: e.clientY - drag.startY, to: dropIndex(e.clientY, rects(), drag.from) };
  }
  function dragEnd() {
    if (!drag) return;
    const { from, to } = drag;
    drag = null;
    if (to !== from) onchange(moveItem(rows, from, to));
  }
</script>

<div class="editor">
  <div class="left">
    {#if rows.length === 0}<p class="muted">No blocks yet. Add one below.</p>{/if}
    <div class="list" bind:this={list}>
      {#each rows as r, i (r.key)}
        {@const b = r.block}
        {@const s = blockSummary(b)}
        <div
          class="row"
          data-key={r.key}
          class:on={i === at}
          class:dragging={drag?.from === i}
          class:drop-before={drag && drag.from !== i && drag.to === i && drag.to < drag.from}
          class:drop-after={drag && drag.from !== i && drag.to === i && drag.to > drag.from}
          style:transform={drag?.from === i ? `translateY(${drag.dy}px)` : undefined}
        >
          <button
            class="handle"
            aria-label={`Move ${s.name}: drag, or press up or down`}
            onpointerdown={(e) => dragStart(e, i)}
            onpointermove={dragMove}
            onpointerup={dragEnd}
            onpointercancel={dragEnd}
            onkeydown={(e) => nudge(e, i)}
          ><Icon name="grip" /></button>
          <button class="pick" aria-pressed={i === at} onclick={() => (chosen = r.key)}>
            <i style:background={color(b)}></i>
            <span class="name">{s.name}</span>
            <span class="power">{s.power}</span>
            <b>{formatDuration(blockDuration(b))}</b>
          </button>
        </div>
      {/each}
    </div>
    <div class="palette" role="group" aria-label="Add a block">
      {#each BLOCK_TYPES as t (t.type)}
        <button onclick={() => add(t.type)}><Icon name="plus" size={16} />{t.label}</button>
      {/each}
    </div>
  </div>

  {#if row}
    {@const b = row.block}
    <section class="card fields" aria-label="Chosen block">
      <div class="head">
        <h2>{blockTypeLabel(b.type)}</h2>
        {#if b.cues?.length}<span class="muted">{b.cues.length} text cue{b.cues.length > 1 ? "s" : ""}</span>{/if}
        <button class="icon" aria-label="Duplicate block" title="Duplicate" onclick={dup}><Icon name="copy" /></button>
        <button class="icon danger" aria-label="Delete block" title="Delete" onclick={del}><Icon name="trash" /></button>
      </div>
      {#if b.type === "ramp"}<Segmented label="Kind of ramp" options={ROLES} value={b.role ?? "ramp"} onchange={(role) => set(at, { role })} />{/if}
    {#if b.type === "intervals"}
      <Stepper row label="Repeats" value={b.repeat} unit="times"
        onstep={(d) => set(at, { repeat: clamp(b.repeat + d, 1, 1000) })}
        onset={(v) => set(at, { repeat: clamp(Math.round(v), 1, 1000) })} />
      <Stepper row label="Work" value={b.on_duration_s} format={formatDuration} parse={parseDuration}
        onstep={(d) => set(at, { on_duration_s: durStep(b.on_duration_s, d) })}
        onset={(v) => set(at, { on_duration_s: setDur(v) })} />
      <Stepper row label="Work power" value={pct(b.on_power)} unit="%" hint={W(b.on_power)}
        onstep={(d) => set(at, { on_power: pctStep(b.on_power, d) })}
        onset={(v) => set(at, { on_power: setPct(v) })} />
      <Stepper row label="Recovery" value={b.off_duration_s} format={formatDuration} parse={parseDuration}
        onstep={(d) => set(at, { off_duration_s: durStep(b.off_duration_s, d, 0) })}
        onset={(v) => set(at, { off_duration_s: setDur(v, 0) })} />
      <Stepper row label="Recovery power" value={pct(b.off_power)} unit="%" hint={W(b.off_power)}
        onstep={(d) => set(at, { off_power: pctStep(b.off_power, d) })}
        onset={(v) => set(at, { off_power: setPct(v) })} />
    {:else}
      <Stepper row label="Duration" value={b.duration_s} format={formatDuration} parse={parseDuration}
        onstep={(d) => set(at, { duration_s: durStep(b.duration_s, d) })}
        onset={(v) => set(at, { duration_s: setDur(v) })} />
      {#if b.type === "steady"}
        <Stepper row label="Power" value={pct(b.power)} unit="%" hint={W(b.power)}
          onstep={(d) => set(at, { power: pctStep(b.power, d) })}
          onset={(v) => set(at, { power: setPct(v) })} />
      {:else if b.type === "ramp"}
        <Stepper row label="From" value={pct(b.power_start)} unit="%" hint={W(b.power_start)}
          onstep={(d) => set(at, { power_start: pctStep(b.power_start, d) })}
          onset={(v) => set(at, { power_start: setPct(v) })} />
        <Stepper row label="To" value={pct(b.power_end)} unit="%" hint={W(b.power_end)}
          onstep={(d) => set(at, { power_end: pctStep(b.power_end, d) })}
          onset={(v) => set(at, { power_end: setPct(v) })} />
      {:else if b.type === "free_ride"}
        <p class="muted">No target: ride as you like.</p>
      {:else}
        <p class="muted">All out, no target.</p>
      {/if}
    {/if}
    </section>
  {/if}
</div>

<style>
  .editor { display: grid; grid-template-columns: minmax(0, 7fr) minmax(0, 5fr); align-items: start; gap: 16px; }
  .list { display: flex; flex-direction: column; gap: 3px; }
  .row { position: relative; display: flex; align-items: center; min-height: 64px; border-radius: 8px; background: var(--low); }
  .row:first-child { border-top-left-radius: 24px; border-top-right-radius: 24px; }
  .row:last-child { border-bottom-left-radius: 24px; border-bottom-right-radius: 24px; }
  .row.on { background: var(--primary-container); color: var(--on-primary-container); border-radius: 24px; }
  .row.dragging { z-index: 3; box-shadow: 0 8px 24px rgb(0 0 0 / 0.35); }
  .row.drop-before { box-shadow: 0 -3px 0 var(--primary); }
  .row.drop-after { box-shadow: 0 3px 0 var(--primary); }
  .handle { display: grid; place-items: center; flex: none; width: 52px; height: 64px; padding: 0; background: transparent; color: inherit; opacity: 0.75; cursor: grab; touch-action: none; }
  .pick { flex: 1; min-width: 0; align-self: stretch; display: flex; align-items: center; gap: 14px; padding: 0 20px 0 4px; background: transparent; color: inherit; text-align: left; font-variant-numeric: tabular-nums; }
  .pick i { flex: none; width: 8px; height: 28px; border-radius: 4px; filter: var(--zone-filter); }
  .name { flex: 1; min-width: 0; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .power { color: var(--muted); }
  .on .power { color: inherit; }
  .pick b { min-width: 3.4rem; text-align: right; font-weight: 700; }
  .palette { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 14px; }
  .palette button { display: flex; align-items: center; gap: 8px; min-height: 48px; padding: 0 18px; background: transparent; border-color: var(--outline); }
  .fields { padding: 16px 24px 18px; }
  .head { display: flex; align-items: center; gap: 6px; min-height: 48px; }
  h2 { margin: 0 auto 0 0; font-size: 1.12rem; }
  .icon { display: grid; place-items: center; width: 48px; height: 48px; padding: 0; background: transparent; }
  .danger { color: var(--bad); }
  p { margin: 10px 0 0; }
  @media (max-width: 960px) { .editor { grid-template-columns: minmax(0, 1fr); } }
</style>
