<script lang="ts">
  // "Add a workout" on a calendar day: the library as one list (type chips, search for touch and
  // keyboard), shortest first. Each row is a glance at the workout (D-49): its power profile on a
  // common scale, name, main set ("4 × 8 min @ 105 %"), and duration, TSS and IF in aligned
  // columns. Tap picks a workout (`onpick`).
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";
  import { library, refreshLibrary } from "./stores/library.svelte";
  import { TYPE_GROUPS, byLength, categoryLabel, matchesQuery, typeGroup, type TypeGroup } from "./libraryView";
  import { hoursMin } from "./format";
  import { longDate } from "./dashboardView";
  import type { Day } from "./analytics";
  import WorkoutProfile from "./WorkoutProfile.svelte";

  let { day, onpick, ongroup, onclose, busy = false }: {
    day: Day; onpick: (workoutId: string) => void; ongroup: () => void; onclose: () => void; busy?: boolean;
  } = $props();

  let group = $state<TypeGroup | "all">("all");
  let query = $state("");

  const groups = $derived(TYPE_GROUPS.filter((g) => library.list.some((w) => typeGroup(w.category) === g.id)));
  const shown = $derived(
    byLength(library.list.filter((w) => (group === "all" || typeGroup(w.category) === group) && matchesQuery(w, query))),
  );

  onMount(() => {
    if (!library.loaded) void refreshLibrary();
  });
</script>

<Sheet label="Add a workout" {onclose}>
  <div class="body">
    <div class="head">
      <div><h2>Add a workout</h2><p class="muted">{longDate(day)}</p></div>
      <label class="search"><Icon name="search" size={20} /><input type="search" placeholder="Search" aria-label="Search workouts" bind:value={query} /></label>
    </div>
    <div class="chips" role="group" aria-label="Workout type">
      <button class:on={group === "all"} aria-pressed={group === "all"} onclick={() => (group = "all")}>All</button>
      {#each groups as g (g.id)}<button class:on={group === g.id} aria-pressed={group === g.id} onclick={() => (group = g.id)}>{g.label}</button>{/each}
    </div>
    <div class="list">
      <button class="row" disabled={busy} onclick={ongroup}>
        <span class="mini icon"><Icon name="group" size={26} /></span>
        <span class="what"><b>Group ride</b><span>Outdoors with others: set the length and how it feels</span></span>
        <Icon name="chevron" size={18} />
      </button>
      {#each shown as w (w.id)}
        <button class="row" disabled={busy} onclick={() => onpick(w.id)}>
          <span class="mini" aria-hidden="true"><WorkoutProfile segments={w.segments} durationS={w.durationS} fixedMax={1.3} /></span>
          <span class="what"><b>{w.name}</b><span>{categoryLabel(w.category)}{w.mainSet ? `, ${w.mainSet.replace(" · ", ", ")}` : ""}</span></span>
          <span class="nums"><b>{hoursMin(w.durationS)}</b><span><b>{Math.round(w.tss)}</b> TSS</span><span><b>{w.if.toFixed(2)}</b> IF</span></span>
        </button>
      {:else}
        <p class="muted">{library.loaded ? "No workout matches." : "Loading…"}</p>
      {/each}
    </div>
  </div>
</Sheet>

<style>
  .body { display: flex; flex-direction: column; gap: 14px; height: min(78dvh, 760px); }
  h2 { margin: 0; font-size: 1.62rem; }
  p { margin: 0; }
  .head { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px 20px; }
  .search { display: flex; align-items: center; gap: 8px; padding-left: 18px; border-radius: 24px; background: var(--high); }
  .search input { width: 13rem; min-height: 48px; padding-left: 0; background: transparent; }
  .search:focus-within { outline: 2px solid var(--primary); }
  .search input:focus-visible { outline: none; }
  .chips { display: flex; flex-wrap: wrap; gap: 8px; }
  .chips button { min-height: 44px; padding: 0 18px; background: transparent; border-color: var(--outline); }
  .chips .on { background: var(--primary); color: var(--on-primary); border-color: transparent; font-weight: 600; }
  .list { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 3px; border-radius: 22px; }
  .row { flex: none; display: flex; align-items: center; gap: 18px; min-height: 72px; padding: 10px 20px; border-radius: 6px; background: var(--mid); font-weight: 400; text-align: left; }
  .row:focus-visible { outline-offset: -3px; }
  .mini { flex: 0 0 128px; height: 46px; }
  .icon { display: grid; place-items: center; }
  .what { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .what b { font-weight: 600; }
  .what b, .what span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what span { color: var(--muted); font-size: 0.92rem; }
  .nums { display: grid; grid-template-columns: 7rem 4.6rem 4.2rem; white-space: nowrap; text-align: right; color: var(--muted); font-size: 0.92rem; font-variant-numeric: tabular-nums; }
  .nums b { color: var(--text); font-size: 1.02rem; }
  @media (max-width: 700px) { .mini { flex-basis: 76px; } .nums { grid-template-columns: auto; } .nums > :last-child { display: none; } }
</style>
