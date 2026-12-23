<script lang="ts">
  // Ride screen side panel: every step, a repeated block once with its count. It follows the current
  // step, and comes back to it 5 s after the rider scrolls. Watts follow the ride's FTP × the
  // current intensity, so they change with harder/easier.
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import type { ChartSegment, Step } from "./ride";
  import { blockName } from "./segmentInfo";
  import { groupRows, groupSteps, stepColor, stepLength, stepTarget, type StepRow } from "./steps";

  let { steps, segments, index, ftpW, intensityPct }: {
    steps: Step[];
    /** Same order as `steps`. */
    segments: ChartSegment[];
    /** Current step (= RideState.segmentIndex). */
    index: number | null;
    ftpW: number;
    intensityPct: number;
  } = $props();

  const RETURN_MS = 5000;
  /** Room kept above the current step: a glimpse of the one before. */
  const PEEK_PX = 60;

  let list: HTMLElement;
  let timer: ReturnType<typeof setTimeout> | undefined;

  /** "Threshold, 95 rpm"; the name is left out where the target already says it. */
  function about(r: StepRow): string {
    const named = r.step.target.kind === "steady" || r.step.target.kind === "ramp";
    const name = named && segments[r.index] ? blockName(segments[r.index]) : "";
    return [name, r.step.cadence ? `${r.step.cadence} rpm` : ""].filter(Boolean).join(", ");
  }

  const groups = $derived(groupSteps(steps));

  function follow(smooth = true) {
    const now = list?.querySelector<HTMLElement>("[aria-current]");
    if (!now) return;
    const top = now.getBoundingClientRect().top - list.getBoundingClientRect().top + list.scrollTop - PEEK_PX;
    const calm = !smooth || matchMedia("(prefers-reduced-motion: reduce)").matches;
    list.scrollTo({ top, behavior: calm ? "instant" : "smooth" });
  }
  /** The rider is scrolling: leave the list alone until they have stopped for a while. */
  function hold() {
    clearTimeout(timer);
    timer = setTimeout(() => {
      timer = undefined;
      follow();
    }, RETURN_MS);
  }
  const moving = () => timer !== undefined && hold();

  $effect(() => {
    void index;
    if (timer === undefined) follow();
  });
  onMount(() => {
    const ro = new ResizeObserver(() => timer === undefined && follow(false));
    ro.observe(list);
    return () => {
      ro.disconnect();
      clearTimeout(timer);
    };
  });
</script>

{#snippet line(r: StepRow)}
  <li class={r.state} aria-current={r.state === "now" ? "step" : undefined}>
    <i style:background={stepColor(r.step)}></i>
    <span class="what">
      <b>{stepTarget(r.step, ftpW, intensityPct)}</b>
      <span>{about(r)}</span>
    </span>
    {#if r.state === "past"}
      <span class="tick"><Icon name="check" /></span>
    {:else}
      <span class="when"><span>{stepLength(r.step.durationS)}</span>{#if r.rep}<b>{r.rep.index}/{r.rep.count}</b>{/if}</span>
    {/if}
  </li>
{/snippet}

<section class="steps" aria-label="Workout steps">
  <ol bind:this={list} onwheel={hold} ontouchmove={hold} onpointerdown={hold} onscroll={moving}>
    {#each groups as g (g.start)}
      {@const rows = groupRows(steps, g, index)}
      {#if rows[0].rep}
        <li class="block"><ol aria-label="Repeated block">{#each rows as r, i (i)}{@render line(r)}{/each}</ol></li>
      {:else}
        {@render line(rows[0])}
      {/if}
    {/each}
  </ol>
</section>

<style>
  .steps { position: relative; min-height: 0; border-radius: 28px; background: var(--low); overflow: hidden; }
  .steps::after { content: ""; position: absolute; inset: auto 0 0; height: 40px; pointer-events: none; background: linear-gradient(transparent, var(--low)); }
  ol { display: flex; flex-direction: column; gap: 4px; margin: 0; padding: 0; list-style: none; }
  .steps > ol { position: absolute; inset: 0; padding: 8px 8px 36px; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: none; }
  .block { flex: none; padding: 4px; border-radius: 22px; background: var(--mid); }
  li:not(.block) { flex: none; display: flex; align-items: center; gap: 12px; min-height: 72px; padding: 8px 12px; border-radius: 18px; color: var(--muted); }
  i { flex: none; width: 8px; height: 40px; border-radius: 4px; filter: var(--zone-filter); }
  .what { flex: 1; min-width: min-content; display: flex; flex-direction: column; font-size: 0.88rem; }
  .what b { font-size: 1.2rem; line-height: 1.3; font-weight: 700; white-space: nowrap; color: var(--text); font-variant-numeric: tabular-nums; }
  .past .what b { color: inherit; }
  .tick { display: flex; color: var(--primary); }
  .when { display: flex; flex-direction: column; align-items: flex-end; white-space: nowrap; font-weight: 600; color: var(--text); font-variant-numeric: tabular-nums; }
  .when b { font-size: 0.94rem; color: var(--muted); }
  li.now { min-height: 84px; background: var(--primary-container); color: var(--on-primary-container); }
  .now b, .now .when { color: inherit; }
  @media (max-width: 1099px) {
    li:not(.block) { gap: 8px; padding-inline: 8px; }
    .what b { font-size: 1.06rem; }
    .when { font-size: 0.94rem; }
  }
</style>
