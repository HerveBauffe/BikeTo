<script lang="ts">
  // Settings › Garmin: which BikeTo bike each Garmin bike is (D-60). Mounted when its row is
  // opened, as reading the list asks Garmin.
  import { onMount } from "svelte";
  import { gearList, gearSet, type GarminBike } from "./garmin";
  import { onGarminSynced } from "./stores/garmin.svelte";
  import { gear, refreshGear } from "./stores/gear.svelte";

  let rows = $state<GarminBike[] | null>(null);
  let error = $state("");
  let saved = $state(false);
  const bikes = $derived(gear.overview?.bikes ?? []);
  /** Matched bikes whose old kilometres would count twice with their old rides. */
  const twice = $derived(bikes.filter((b) => (b.startKm > 0 || b.startHours > 0) && rows?.some((r) => r.bikeId === b.id)).map((b) => b.name));

  async function load() {
    error = "";
    try {
      [rows] = await Promise.all([gearList(), refreshGear(true)]);
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => {
    void load();
    return onGarminSynced(() => (saved = false));
  });

  async function match(row: GarminBike, select: HTMLSelectElement) {
    const bikeId = select.value || null;
    error = "";
    saved = false;
    try {
      await gearSet(row.uuid, bikeId);
      row.bikeId = bikeId;
      saved = true;
    } catch (e) {
      select.value = row.bikeId ?? ""; // what is really stored
      error = String(e);
    }
  }
</script>

<p class="hint muted">The first sync after matching gives every ride the bike it has in Garmin Connect, even where you had picked another. A bike you pick after that stays.</p>
{#if error}
  <p class="err" role="alert">{error}</p>
{/if}
{#if rows}
  {#each rows as row (row.uuid)}
    <label class="row">
      <span>{row.name}{#if row.retired}{" "}<small class="muted">retired</small>{/if}</span>
      <select value={row.bikeId ?? ""} onchange={(e) => match(row, e.currentTarget)}>
        <option value="">Not matched</option>
        {#each bikes as b (b.id)}<option value={b.id}>{b.name}</option>{/each}
      </select>
    </label>
  {:else}
    <p class="hint muted">No bike found in your Garmin gear.</p>
  {/each}
  {#if rows.length && !bikes.length}<p class="hint muted">Add your bikes in the Gear tab first.</p>{/if}
  {#if twice.length}
    <p class="warn">{twice.join(", ")}: "Used before tracking" is set in Gear. Once your old rides are imported, that distance and time count twice; set them to 0.</p>
  {/if}
  {#if saved}<p class="hint" role="status">Saved. The next sync updates your rides.</p>{/if}
{:else if error}
  <button onclick={load}>Try again</button>
{:else}
  <p class="hint muted">Reading your Garmin gear…</p>
{/if}

<style>
  .row { display: flex; align-items: center; justify-content: space-between; gap: 1rem; min-height: 44px; padding: 0.3rem 0.25rem; }
  .row select { min-height: 44px; max-width: 50%; }
  .hint { font-size: 0.8rem; margin: 0.4rem 0.25rem 0.6rem; }
  .err { color: var(--bad); font-size: 0.85rem; margin: 0.4rem 0.25rem; }
  .warn { color: var(--warn, var(--text)); font-size: 0.85rem; margin: 0.4rem 0.25rem; }
  small { font-size: 0.8rem; }
</style>
