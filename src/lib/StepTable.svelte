<script lang="ts">
  // Per-step comparison of a ride with its planned workout (D-55). The verdict mark is the
  // accent when the step hit its target, muted otherwise (never a red/green judgement).
  import { clock } from "./format";
  import type { StepRow } from "./workoutFit";

  let { rows }: { rows: StepRow[] } = $props();

  const mark = { hit: "✓", under: "↓", over: "↑" } as const;
  const word = { hit: "On target", under: "Under target", over: "Over target" } as const;
</script>

<div class="wrap">
  <table>
    <thead>
      <tr><th>Step</th><th>Planned</th><th>Done</th><th>Target W</th><th>Avg W</th><th><span class="sr">Verdict</span></th></tr>
    </thead>
    <tbody>
      {#each rows as r, i (i)}
        <tr class:skipped={r.actualS === 0}>
          <td class="step">{r.label}</td>
          <td>{clock(r.plannedS)}</td>
          <td>{r.actualS ? clock(r.actualS) : "—"}</td>
          <td>{r.targetW == null ? "—" : Math.round(r.targetW)}</td>
          <td>{r.avgW == null ? "—" : Math.round(r.avgW)}</td>
          <td class="v" class:hit={r.verdict === "hit"}>
            {#if r.verdict}<span title={word[r.verdict]} aria-label={word[r.verdict]}>{mark[r.verdict]}</span>{/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .wrap { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; font-size: 0.94rem; }
  th { text-align: right; font-size: 0.88rem; font-weight: 500; color: var(--muted); padding: 0 0.5rem 0.4rem; }
  td { text-align: right; padding: 0.4rem 0.5rem; border-top: 1px solid var(--line); }
  th:first-child, td.step { text-align: left; padding-left: 0; }
  td.step { color: var(--text); }
  tr.skipped td { color: var(--muted); }
  td.v { text-align: center; width: 2rem; color: var(--muted); font-weight: 700; }
  td.v.hit { color: var(--primary); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
