<script lang="ts" generics="A extends string">
  // What each controller button does: a drawing of the two halves, and the same buttons as a list.
  // Tap one, or press it on the controller, and pick its action from the sheet. Each pick is saved
  // at once; a refused one says why.
  import type { Button } from "./devices";
  import ButtonGlyph from "./ButtonGlyph.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";
  import { buttonsOf } from "./settings";
  import { devices } from "./stores/devices.svelte";

  let { table, actions, onpick, find = true }: {
    table: Partial<Record<Button, A>>;
    actions: { action: A | null; label: string; note?: string }[];
    /** Save a choice; returns why it can't be, or null. */
    onpick: (b: Button, a: A | null) => Promise<string | null>;
    /** A press on the controller opens its button. */
    find?: boolean;
  } = $props();

  let picking = $state<Button | null>(null);
  let problem = $state<string | null>(null);
  const shown = $derived(buttonsOf(devices.controller.connected ? devices.controller.name : ""));
  const sides = $derived((["left", "right"] as const).map((side) => ({ side, buttons: shown.filter((b) => b.side === side) })));
  const chosen = $derived(shown.find((b) => b.button === picking) ?? null);
  const of = (b: Button): A | null => table[b] ?? null;
  const label = (a: A | null) => actions.find((x) => x.action === a)?.label ?? "Nothing";

  function open(b: Button) {
    problem = null;
    picking = b;
  }

  // Only presses made while this page is open.
  let seen = devices.pressed?.at ?? 0;
  $effect(() => {
    const p = devices.pressed;
    if (!p || p.at <= seen) return;
    seen = p.at;
    if (find) open(p.button);
  });

  async function pick(a: A | null) {
    if (!picking) return;
    problem = await onpick(picking, a);
    if (!problem) picking = null;
  }
</script>

<div class="pods">
  {#each sides as s (s.side)}
    <div class="pod {s.side}" role="group" aria-label="{s.side} half">
      {#each s.buttons as b (b.button)}
        <button class="key {b.button}" class:none={!of(b.button)} class:on={picking === b.button} aria-label="{b.label}: {label(of(b.button))}" onclick={() => open(b.button)}>
          <ButtonGlyph button={b.button} />
        </button>
      {/each}
    </div>
  {/each}
</div>

<div class="lists">
  {#each sides as s (s.side)}
    <ul>
      {#each s.buttons as b (b.button)}
        <li>
          <button onclick={() => open(b.button)}>
            <span class="g"><ButtonGlyph button={b.button} /></span>
            <span class="what"><b class:none={!of(b.button)}>{label(of(b.button))}</b><small class="muted">{b.label}</small></span>
            <Icon name="chevron" size={18} />
          </button>
        </li>
      {/each}
    </ul>
  {/each}
</div>

{#if chosen}
  <Sheet label="Action of {chosen.label}" onclose={() => (picking = null)}>
    <h2>{#if chosen.label.length > 1}<ButtonGlyph button={chosen.button} /> {chosen.label}{:else}Button {chosen.label}{/if}</h2>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    <div class="choices" role="radiogroup" aria-label="Action">
      {#each actions as a (a.action)}
        <button role="radio" aria-checked={a.action === of(chosen.button)} onclick={() => pick(a.action)}>
          <span>{a.label}{#if a.note}<small class="muted">{a.note}</small>{/if}</span>
          {#if a.action === of(chosen.button)}<Icon name="check" size={20} />{/if}
        </button>
      {/each}
    </div>
  </Sheet>
{/if}

<style>
  .pods { display: flex; justify-content: center; gap: 12px; margin: 4px 0 20px; }
  .pod {
    display: grid; grid-template-columns: repeat(3, 44px); grid-template-rows: 40px repeat(3, 44px) 40px; gap: 3px; place-items: center;
    padding: 10px; background: var(--high); border-radius: 40px 28px 28px 60px;
  }
  .pod.right { border-radius: 28px 40px 60px 28px; }
  .key { display: grid; place-items: center; width: 44px; height: 44px; padding: 0; border-radius: 50%; background: var(--secondary-container); color: var(--on-secondary-container); font-size: 1.15rem; }
  .key.none { background: transparent; box-shadow: inset 0 0 0 1.5px var(--outline); color: var(--muted); }
  .key.on { background: var(--primary); color: var(--on-primary); }
  .key :global(.glyph) { border: 0; font-size: 1rem; }
  .up, .y { grid-area: 2 / 2; }
  .left:is(button), .z { grid-area: 3 / 1; }
  .right:is(button), .a { grid-area: 3 / 3; }
  .down, .b { grid-area: 4 / 2; }
  .shiftUp, .shiftDown { grid-area: 1 / 1 / 2 / 4; width: 100%; height: 36px; border-radius: 18px 18px 8px 8px; }
  .onOff, .powerUp { grid-area: 5 / 2; width: 64px; height: 34px; border-radius: 17px; }
  .lists { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 3px 16px; }
  ul { display: grid; gap: 3px; margin: 0; padding: 0; list-style: none; align-content: start; }
  li button { display: flex; align-items: center; gap: 14px; width: 100%; min-height: 56px; padding: 6px 14px; border-radius: 8px; background: var(--high); text-align: left; font-weight: 400; }
  li:first-child button { border-radius: 18px 18px 8px 8px; }
  li:last-child button { border-radius: 8px 8px 18px 18px; }
  .g { display: grid; place-items: center; width: 34px; }
  .what { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .what b { font-weight: 600; }
  .what .none { color: var(--muted); font-weight: 400; }
  small { font-size: 0.86rem; }
  h2 { display: flex; align-items: center; gap: 12px; margin: 0 0 16px; font-size: 1.4rem; }
  .problem { margin: 0 0 12px; color: var(--warn); }
  .choices { display: grid; gap: 3px; }
  .choices button { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 52px; padding: 8px 20px; border-radius: 8px; background: var(--high); text-align: left; font-weight: 500; }
  .choices button:first-child { border-radius: 20px 20px 8px 8px; }
  .choices button:last-child { border-radius: 8px 8px 20px 20px; }
  .choices button[aria-checked="true"] { background: var(--secondary-container); color: var(--on-secondary-container); }
  .choices small { display: block; font-weight: 400; }
</style>
