<script lang="ts">
  // The ride in a headline and two facts at most; it informs, the plan doesn't react to it (D-34).
  import type { Verdict } from "./rideInsight";
  let { verdict }: { verdict: Verdict } = $props();
</script>

<p class="headline">{verdict.headline}</p>
{#each verdict.facts as f (f)}<p>{f}</p>{/each}

<style>
  p { margin: 8px 0 0; }
  .headline { margin: 0; font-size: 1.45rem; line-height: 1.25; font-weight: 700; letter-spacing: -0.01em; text-wrap: balance; }
</style>
