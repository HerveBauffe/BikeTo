<script lang="ts">
  // App shell: navigation rail, store-based routing, and the input wiring. The Action bus (keyboard + Zwift Ride)
  // only does something on the Ride screen (D-36); elsewhere buttons are ignored and keys behave normally.
  import { onMount } from "svelte";
  import NavRail from "./lib/NavRail.svelte";
  import { activeTab } from "./lib/nav";
  import { installBack, shellReady } from "./lib/shell";
  import { dispatchButton, dispatchKey } from "./lib/input";
  import { router } from "./lib/stores/router.svelte";
  import { startDeviceListeners } from "./lib/stores/devices.svelte";
  import { startGatewayListener } from "./lib/stores/gateway.svelte";
  import { startRideListeners } from "./lib/stores/session.svelte";
  import { applyTheme, initRiderSettings, refreshRider } from "./lib/stores/settings.svelte";
  import Today from "./screens/Today.svelte";
  import Library from "./screens/Library.svelte";
  import Settings from "./screens/Settings.svelte";
  import Ride from "./screens/Ride.svelte";
  import Summary from "./screens/Summary.svelte";
  import Activity from "./screens/Activity.svelte";
  import Workout from "./screens/Workout.svelte";
  import Editor from "./screens/Editor.svelte";
  import Block from "./screens/Block.svelte";
  import Dashboard from "./screens/Dashboard.svelte";
  import Calendar from "./screens/Calendar.svelte";
  import Plan from "./screens/Plan.svelte";
  import PlanGrid from "./screens/PlanGrid.svelte";
  import Strength from "./screens/Strength.svelte";
  import MyTime from "./screens/MyTime.svelte";
  import Gear from "./screens/Gear.svelte";
  import Bike from "./screens/Bike.svelte";
  import Component from "./screens/Component.svelte";
  import { history } from "./lib/stores/activities.svelte";
  import { gear, refreshGear } from "./lib/stores/gear.svelte";
  import { session } from "./lib/stores/session.svelte";
  import { startGarminListeners, onGarminSynced } from "./lib/stores/garmin.svelte";
  import { listen } from "@tauri-apps/api/event";
  import { rideLeft, startSyncListeners, startupSync } from "./lib/stores/sync.svelte";

  onMount(() => {
    applyTheme();
    installBack();
    if (router.screen !== "home") shellReady();
    initRiderSettings().catch(() => {});
    refreshGear(true);
    // WebDAV (D-45), then Garmin (D-42) when its last run is more than 1 h old.
    void startupSync();
    // The rider's FTP and HR anchors follow the threshold history: a Garmin run that changed
    // them, or a re-analysis, means the stored rider moved (D-50, D-51).
    const offSynced = onGarminSynced((r) => {
      void refreshGear(true); // new rides, or other bikes on them
      if (r && (r.thresholds?.length ?? 0) > 0) void refreshRider().catch(() => {});
    });
    const offChanged = listen("analytics:changed", () => void refreshRider().catch(() => {}));
    const cleanups = [
      offSynced,
      () => void offChanged.then((f) => f()).catch(() => {}),
      startDeviceListeners(dispatchButton),
      startRideListeners(),
      startGatewayListener(),
      startGarminListeners(),
      startSyncListeners(),
    ];
    const onKey = (e: KeyboardEvent) => dispatchKey(e);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      cleanups.forEach((f) => f());
    };
  });

  const alertCount = $derived(gear.overview?.alerts.length ?? 0);

  // A saved ride can make maintenance due: refresh the Gear badge.
  $effect(() => {
    if (session.recorded?.activity) refreshGear(true);
  });

  // A sync after a saved ride that was refused while the finished ride was loaded: retry once it is left.
  $effect(() => {
    if (!session.info) rideLeft();
  });
</script>

{#if router.screen === "ride"}
  <Ride />
{:else}
  {#if router.screen !== "summary"}<NavRail active={activeTab(router.screen)} alerts={alertCount} />{/if}
  <div class="shell" class:full={router.screen === "summary"}>
    <main>
      {#if router.screen === "home"}<Today />
      {:else if router.screen === "library"}<Library />
      {:else if router.screen === "settings"}<Settings />
      {:else if router.screen === "summary"}<Summary />
      {:else if router.screen === "activity"}{#key history.current?.id}<Activity />{/key}
      {:else if router.screen === "workout"}<Workout />
      {:else if router.screen === "editor"}<Editor />
      {:else if router.screen === "dashboard"}<Dashboard />
      {:else if router.screen === "block"}<Block />
      {:else if router.screen === "calendar"}<Calendar />
      {:else if router.screen === "plan"}<Plan />
      {:else if router.screen === "planGrid"}<PlanGrid />
      {:else if router.screen === "week"}<MyTime />
      {:else if router.screen === "strength"}<Strength />
      {:else if router.screen === "gear"}<Gear />
      {:else if router.screen === "bike"}<Bike />
      {:else if router.screen === "component"}{#key gear.componentId}<Component />{/key}
      {/if}
    </main>
  </div>
{/if}

<style>
  /* Behind the phone's status bar, over the scrolled page (under the sheets). */
  .shell::before { content: ""; position: fixed; z-index: 5; inset: 0 0 auto; height: var(--safe-t); background: var(--bg); }
  .shell { padding: calc(1.75rem + var(--safe-t)) calc(2rem + var(--safe-r)) calc(var(--nav-h) + 2rem + var(--safe-b)) calc(var(--nav-w) + 2rem); }
  .shell.full { padding: calc(1.75rem + var(--safe-t)) 2rem calc(2rem + var(--safe-b)); }
  main { max-width: 1200px; margin: 0 auto; }
  /* The month takes the whole window: seven days and a week's totals side by side. */
  main:has(> :global(.month)) { max-width: 1920px; }
  main > :global(:first-child), main > :global(:first-child > h1:first-child) { margin-top: 0; }
  @media (max-height: 499px) { .shell { padding-top: calc(0.5rem + var(--safe-t)); } }
  @media (max-width: 839px) { .shell { padding: calc(0.75rem + var(--safe-t)) 1rem calc(var(--nav-h) + 1.5rem); }
    .shell.full { padding: calc(0.75rem + var(--safe-t)) 1rem calc(1.5rem + var(--safe-b)); } }
</style>
