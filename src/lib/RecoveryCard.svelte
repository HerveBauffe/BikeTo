<script lang="ts">
  // Today: offers to continue, save or discard rides left unfinished by a crash (journal in SQLite).
  import { onMount } from "svelte";
  import { clock, dateTime } from "./format";
  import { history, refreshPending, recoverRide, discardRide, openActivity } from "./stores/activities.svelte";
  import { continueRide, session } from "./stores/session.svelte";

  let confirmDiscard = $state<string | null>(null);
  let note = $state<string | null>(null);
  let busy = $state(false);

  onMount(() => void refreshPending());

  /** Reload the ride where it stopped (paused) and go to the Ride screen. */
  async function resume(rideId: string) {
    if (busy) return;
    busy = true;
    note = null;
    await continueRide(rideId);
    if (session.error) note = session.error;
    else history.pending = history.pending.filter((p) => p.rideId !== rideId);
    busy = false;
  }

  async function save(rideId: string) {
    if (busy) return;
    busy = true;
    try {
      const r = await recoverRide(rideId);
      if (r.activity) openActivity(r.activity);
      else note = r.note;
    } catch (e) {
      note = String(e);
    }
    busy = false;
  }

  async function discard(rideId: string) {
    if (confirmDiscard !== rideId) {
      confirmDiscard = rideId;
      return;
    }
    try {
      await discardRide(rideId);
    } catch (e) {
      note = String(e);
    }
    confirmDiscard = null;
  }
</script>

{#each history.pending as p (p.rideId)}
  <section class="card recover" aria-label="Unfinished ride">
    <div class="text">
      <b>Recover unfinished ride</b>
      <span class="muted">
        {p.name}, {dateTime(p.startTimeMs)}, {clock(p.movingS)} riding{#if p.canContinue && p.elapsedS != null}, stopped at {clock(p.elapsedS)}{/if}
      </span>
    </div>
    <div class="actions">
      {#if p.canContinue}
        <button class="primary" disabled={busy} onclick={() => resume(p.rideId)}>Continue ride</button>
      {/if}
      <button class:primary={!p.canContinue} disabled={busy} onclick={() => save(p.rideId)}>Save as activity</button>
      <button class="danger" onclick={() => discard(p.rideId)} onblur={() => (confirmDiscard = null)}>
        {confirmDiscard === p.rideId ? "Press again to discard" : "Discard"}
      </button>
    </div>
  </section>
{/each}
{#if note}<p class="muted note">{note}</p>{/if}

<style>
  .recover {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem; flex-wrap: wrap;
    margin: 0.5rem 0 1rem; border: 1px solid var(--warn);
  }
  .text { display: flex; flex-direction: column; gap: 0.2rem; }
  .actions { display: flex; gap: 0.5rem; }
  .actions button { padding: 0.75rem 1.25rem; }
  .danger { color: var(--bad); }
  .note { margin: 0 0 1rem; }
</style>
