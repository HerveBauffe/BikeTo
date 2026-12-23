<script lang="ts">
  // What the week offers against "You ride now" (hours a week, all rides counted: also those
  // outside the app). The plan starts from that time. The parent owns the hours.
  import Stepper from "./Stepper.svelte";
  import { gridTotals, type DaySlot } from "./plan";
  import { appHoursHint, clampHours, hm, stepHours, timeBar } from "./planWizard";

  let { grid, hours, appHours = null, onchange }: {
    grid: DaySlot[];
    /** "You ride now". */
    hours: number;
    /** BikeTo's last-4-weeks hours per week (null without rides). */
    appHours?: number | null;
    onchange: (h: number) => void;
  } = $props();

  const totals = $derived(gridTotals(grid));
  const bar = $derived(timeBar(totals.minutes, hours));
  const delta = $derived(totals.minutes - Math.round(hours * 60));
  const hint = $derived(appHoursHint(appHours, hours));
</script>

<section class="card" aria-label="Time you have">
  <p class="hero"><b>{hm(totals.minutes)}</b> <span>a week, {totals.rides} {totals.rides === 1 ? "day" : "days"}</span></p>
  <div class="track" aria-hidden="true"><i style:width={`${bar.available}%`}></i><span style:left={`${bar.marker}%`}></span></div>
  <p class="muted">{Math.abs(delta) <= 30 ? "About what you ride now" : delta > 0 ? `${hm(delta)} more than you ride now` : `${hm(-delta)} less than you ride now`}</p>
  <Stepper row label="You ride now" value={hours} unit="h a week" width="3rem" format={(h) => String(h)}
    onstep={(d) => onchange(stepHours(hours, d))} onset={(v) => onchange(clampHours(v))} />
  <p class="muted small">Count all your rides, also those outside BikeTo. The plan starts from there. {hint ?? ""}</p>
</section>

<style>
  p { margin: 0; }
  .hero b { font-size: 2.2rem; font-weight: 700; }
  .hero span { color: var(--muted); font-weight: 500; }
  .track { position: relative; height: 10px; margin: 14px 0 10px; border-radius: 5px; background: var(--highest); }
  .track i { position: absolute; inset: 0 auto 0 0; border-radius: 5px; background: var(--primary); }
  .track span { position: absolute; top: -5px; bottom: -5px; width: 4px; margin-left: -2px; border-radius: 2px; background: var(--now); }
  .small { font-size: 0.9rem; }
</style>
