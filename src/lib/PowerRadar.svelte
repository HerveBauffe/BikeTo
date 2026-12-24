<script lang="ts">
  // Power radar (D-66): the best watts at twelve durations, the last eight weeks over the best ever.
  // Tap a duration to read both efforts; the bars below say how near each group is to its best.
  import type { CurvePoint } from "./analytics";
  import { dateOfMs, durationLabel } from "./dashboardView";
  import { RADAR_GROUPS, arc, groupPct, onCircle, polygon, radar } from "./powerRadar";
  import Segmented from "./Segmented.svelte";
  import { history, openActivity, refreshHistory } from "./stores/activities.svelte";

  let { curve, recent, weightKg }: { curve: CurvePoint[]; recent: CurvePoint[]; weightKg: number | null } = $props();

  const spokes = $derived(radar(curve, recent));
  let show = $state<"recent" | "best">("recent");
  let picked = $state(5);

  // Drawn in a 450-wide box: room for "1000 W" on both sides.
  const W = 450;
  const C = W / 2;
  const R = 116;
  const RING = 132;
  const N = 12;
  const spoke = $derived(spokes?.[picked] ?? null);
  /** Each group's arc, half a step past its first and last durations. */
  const arcs = RADAR_GROUPS.map((g, i) => {
    const before = RADAR_GROUPS.slice(0, i).reduce((n, x) => n + x.durations.length, 0);
    return { ...g, d: arc(C, RING, (before - 0.5) / N + 0.003, (before + g.durations.length - 0.5) / N - 0.003) };
  });
  const color = (id: string) => RADAR_GROUPS.find((g) => g.id === id)!.color;
  /** Along the ring, upright in the lower half too. */
  const tilt = (i: number) => (i > 3 && i < 9 ? i * 30 - 180 : i * 30);
  const perKg = (w: number) => (weightKg ? `, ${(w / weightKg).toFixed(1)} W/kg` : "");
  const shown = (i: number) => (show === "recent" ? spokes![i].recent : spokes![i].best);

  async function open(id: string) {
    if (!history.loaded) await refreshHistory();
    const a = history.list.find((x) => x.id === id);
    if (a) openActivity(a);
  }

  function key(e: KeyboardEvent) {
    const by = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    picked = (picked + by + N) % N;
  }
</script>

{#if spokes}
  <div class="body">
    <div class="wheel">
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <svg viewBox="0 {C - 190} {W} 380" role="group" tabindex="0" onkeydown={key} aria-label="Best power at twelve durations. Arrows change the duration.">
        {#each [0.25, 0.5, 0.75, 1] as r (r)}<circle class="grid" cx={C} cy={C} r={R * r} />{/each}
        {#each spokes as s, i (s.durationS)}
          {@const [x, y] = onCircle(C, R, i / N)}
          <line class="grid" x1={C} y1={C} x2={x} y2={y} />
        {/each}
        <polygon class="best" points={polygon(C, R, spokes.map((s) => s.bestR))} />
        <polygon class="recent" points={polygon(C, R, spokes.map((s) => s.recentR))} />
        <g class="ring">{#each arcs as a (a.id)}<path d={a.d} stroke={a.color} />{/each}</g>
        {#if spoke}
          {@const [bx, by] = onCircle(C, R * spoke.bestR, picked / N)}
          {@const [rx, ry] = onCircle(C, R * spoke.recentR, picked / N)}
          {#if spoke.best}<circle class="mark best" cx={bx} cy={by} r="5" />{/if}
          {#if spoke.recent}<circle class="mark recent" cx={rx} cy={ry} r="5" />{/if}
        {/if}
        {#each spokes as s, i (s.durationS)}
          {@const [x, y] = onCircle(C, RING, i / N)}
          {@const [wx, wy] = onCircle(C, 163, i / N)}
          {@const p = shown(i)}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <g class="spoke" class:on={i === picked} onclick={() => (picked = i)}>
            <path class="hit" d={arc(C, 155, (i - 0.5) / N, (i + 0.5) / N)} />
            <text class="dur" transform="translate({x.toFixed(1)} {y.toFixed(1)}) rotate({tilt(i)})" dy="0.35em">{durationLabel(s.durationS).replace("1 h", "60 min")}</text>
            <text class="watts" x={wx} y={wy} dy="0.35em" text-anchor={i % 6 === 0 ? "middle" : i < 6 ? "start" : "end"}>{p ? `${Math.round(p.watts)} W` : "—"}</text>
          </g>
        {/each}
      </svg>
      <Segmented label="Watts shown" value={show} onchange={(v) => (show = v)} options={[{ value: "recent", label: "8 weeks" }, { value: "best", label: "Best ever" }]} />
    </div>

    <div class="side">
      {#if spoke}
        <div class="readout" aria-live="polite">
          <b class="when">{durationLabel(spoke.durationS)}</b>
          {#each [{ k: "recent", label: "Last 8 weeks", p: spoke.recent }, { k: "best", label: "Best ever", p: spoke.best }] as row (row.k)}
            <button disabled={!row.p} onclick={() => row.p && open(row.p.activityId)}>
              <span class="name"><i class={row.k}></i>{row.label}</span>
              {#if row.p}<span><b>{Math.round(row.p.watts)} W</b>{perKg(row.p.watts)}</span><span class="date">{dateOfMs(row.p.startTime)}</span>{:else}<span>No effort</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
      <ul class="groups">
        {#each RADAR_GROUPS as g (g.id)}
          {@const pct = groupPct(spokes, g.id)}
          <li>
            <div><span class="g">{g.label} <span class="muted">{g.range}</span></span><span>{pct == null ? "No effort in 8 weeks" : `${Math.round(pct)} % of your best`}</span></div>
            <div class="track"><i style:width="{pct ?? 0}%" style:background={color(g.id)}></i></div>
          </li>
        {/each}
      </ul>
    </div>
  </div>
{:else}
  <p class="muted">The radar needs best efforts at three durations or more, from 15 s to 1 h.</p>
{/if}

<style>
  .body { display: grid; grid-template-columns: minmax(0, 480px) minmax(0, 1fr); gap: 16px 40px; align-items: center; }
  .wheel { display: flex; flex-direction: column; align-items: center; gap: 12px; min-width: 0; }
  svg { display: block; width: 100%; border-radius: 16px; }
  .grid { fill: none; stroke: var(--line); }
  polygon { stroke-width: 2; stroke-linejoin: round; }
  polygon.best { fill: color-mix(in srgb, var(--primary) 32%, transparent); stroke: var(--primary); }
  polygon.recent { fill: color-mix(in srgb, var(--series-2) 45%, transparent); stroke: var(--series-2); }
  .mark { stroke: var(--low); stroke-width: 2; }
  .mark.best { fill: var(--primary); }
  .mark.recent { fill: var(--series-2); }
  .ring { fill: none; stroke-width: 24; filter: var(--zone-filter); }
  .spoke { cursor: pointer; }
  .hit { fill: none; stroke: transparent; stroke-width: 80; }
  .dur { fill: #14141c; font-size: 14px; font-weight: 700; text-anchor: middle; }
  .watts { fill: var(--muted); font-size: 17px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .on .watts { fill: var(--text); font-weight: 800; text-decoration: underline; text-underline-offset: 4px; }
  .side { display: grid; gap: 20px; min-width: 0; }
  .readout { display: grid; gap: 3px; }
  .when { font-size: 1.12rem; margin-bottom: 5px; }
  .readout button { display: grid; grid-template-columns: 1fr auto; gap: 0 12px; padding: 10px 16px; border-radius: 8px; background: var(--high); text-align: left; font-weight: 400; font-variant-numeric: tabular-nums; }
  .readout button:first-of-type { border-radius: 18px 18px 8px 8px; }
  .readout button:last-of-type { border-radius: 8px 8px 18px 18px; }
  .readout button > span:nth-child(2) { text-align: right; }
  .name { display: flex; align-items: center; gap: 8px; }
  .name i { width: 12px; height: 12px; border-radius: 50%; background: var(--primary); }
  .name i.recent { background: var(--series-2); }
  .date { grid-column: 2; text-align: right; color: var(--muted); font-size: 0.88rem; }
  .groups { display: grid; gap: 14px; margin: 0; padding: 0; list-style: none; font-variant-numeric: tabular-nums; }
  .groups li > div:first-child { display: flex; justify-content: space-between; gap: 12px; margin-bottom: 8px; }
  .g { font-weight: 600; }
  .g .muted { font-weight: 400; }
  .track { height: 8px; border-radius: 4px; background: var(--highest); overflow: hidden; }
  .track i { display: block; height: 100%; border-radius: 4px; filter: var(--zone-filter); }
  p { margin: 0; }
  @media (max-width: 800px) { .body { grid-template-columns: minmax(0, 1fr); } }
</style>
