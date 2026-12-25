<script lang="ts">
  // The hard efforts of a ride: a bar per effort (or per set of short ones), in its zone's colour. The
  // planned power fills the bar, so what is missing shows; over it, the figure says by how much.
  // Amber is under the plan, as in the step table (D-55).
  import { ZONES, zoneIndex } from "./chart";
  import { effortDiff, effortFill, effortRows, effortsNote, effortsTitle, type Efforts } from "./rideInsight";

  let { efforts, ftpW }: { efforts: Efforts; ftpW: number | null } = $props();

  const rows = $derived(effortRows(efforts));
  const note = $derived(effortsNote(rows));
  const planned = $derived(rows.some((r) => r.target != null));
  const hr = $derived(rows.some((r) => r.hr != null));
  const sets = $derived(rows.length > 0 && rows[0].label.includes("×"));
  const cols = $derived(["3.7rem", planned && "3.4rem", hr && "4.4rem"].filter(Boolean).join(" "));
</script>

<h2>{effortsTitle(efforts)}</h2>
{#if note}<p class="muted">{note}</p>{/if}
<ol style:--cols={cols} style:--label={sets ? "5rem" : "1.2rem"}>
  {#each rows as r, i (i)}
    <li>
      <span class="label">{r.label}</span>
      <span class="bar" aria-hidden="true">
        {#if r.watts != null}<i style:width="{effortFill(r, rows) * 100}%" style:background={ftpW ? ZONES[zoneIndex(r.watts / ftpW)].color : "var(--primary)"}></i>{/if}
      </span>
      {#if r.watts == null}<span class="out">{r.ridden ? "No power" : "Not ridden"}</span>
      {:else}
        <b>{Math.round(r.watts)} W</b>
        {#if planned}<span class="diff" class:under={r.under}>{effortDiff(r) ?? ""}<span class="sr"> against the plan</span></span>{/if}
        {#if hr}<span class="hr">{r.hr == null ? "—" : `${Math.round(r.hr)} bpm`}</span>{/if}
      {/if}
    </li>
  {/each}
</ol>

<style>
  h2 { margin: 0; font-size: 1.06rem; }
  p { margin: 2px 0 0; font-size: 0.88rem; }
  ol { margin: 12px 0 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  li { display: grid; grid-template-columns: var(--label) minmax(0, 1fr) var(--cols); gap: 12px; align-items: center; min-height: 34px; }
  .label { white-space: nowrap; }
  .bar { height: 14px; border-radius: 7px; background: var(--high); overflow: hidden; }
  .bar i { display: block; height: 100%; border-radius: 7px; filter: var(--zone-filter); }
  b, .diff, .hr, .out { text-align: right; white-space: nowrap; }
  .diff, .hr, .out { color: var(--muted); }
  .diff.under { color: var(--warn); font-weight: 600; }
  .out { grid-column: 3 / -1; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  /* On a phone the bar has a line of its own. */
  @media (max-width: 600px) {
    li { grid-template-columns: minmax(0, 1fr) var(--cols); gap: 4px 8px; padding: 6px 0; }
    .bar { grid-row: 2; grid-column: 1 / -1; }
    .out { grid-column: 2 / -1; }
  }
</style>
