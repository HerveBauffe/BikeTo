<script lang="ts">
  // Main navigation: a rail on the left, or a bar at the bottom of narrow windows. Its size is
  // `--nav-w` / `--nav-h` (app.css), so pages and pinned bars leave it room.
  import Logo from "./Logo.svelte";
  import { TABS, type NavIcon } from "./nav";
  import { devices } from "./stores/devices.svelte";
  import { go, type Screen } from "./stores/router.svelte";

  let { active, alerts }: { active: Screen | null; alerts: number } = $props();

  const ICONS: Record<NavIcon, string> = {
    today: "M6.5 5h11a3 3 0 0 1 3 3v9.500a3 3 0 0 1-3 3h-11a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3zM3.5 10h17M8 2.800V6M16 2.800V6M7.8 15h1",
    library: "M3 19v-5h3.500V9H10v10M10 19V5h4v14M14 19v-7h3.500v7M17.5 19v-3.500H21V19",
    progress: "M3.5 17.500l5.2-6 4.3 3.6 7.5-9",
    gear: "M9.4 15.500a3.6 3.6 0 1 1-7.2 0 3.6 3.6 0 0 1 7.2 0zM21.8 15.500a3.6 3.6 0 1 1-7.2 0 3.6 3.6 0 0 1 7.2 0zM5.8 15.500l3.5-7h6l2.9 7M9.3 8.500l3 7H5.800M15.3 8.500l-3 7M8 6.200h2.700M15.3 8.500l-.8-2.700H17",
  };
  const links = $derived([
    { label: "Trainer", on: devices.trainer.connected },
    { label: "Ride", title: "Controller", on: devices.controller.connected },
  ]);
</script>

<nav aria-label="Main">
  <div class="logo"><Logo size={28} /></div>
  {#each TABS as t (t.screen)}
    <button class="tab" aria-current={active === t.screen ? "page" : undefined} onclick={() => go(t.screen)}>
      <span class="pill">
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[t.icon]} /></svg>
        {#if t.screen === "gear" && alerts}<span class="alert" title="Maintenance due" role="img" aria-label={`${alerts} maintenance due`}>{alerts}</span>{/if}
      </span>
      {t.label}
    </button>
  {/each}
  <div class="links" role="group" aria-label="Connections">
    {#each links as l (l.label)}
      <span title={l.title ?? l.label}><i class="dot" class:on={l.on} role="img" aria-label={l.on ? "Connected" : "Not connected"}></i>{l.label}</span>
    {/each}
  </div>
</nav>

<style>
  /* Below the dialogs (z-index 10): their scrim covers it. */
  nav {
    position: fixed; z-index: 6; inset: 0 auto 0 0; width: var(--nav-w); overflow-y: auto; scrollbar-width: none;
    display: flex; flex-direction: column; align-items: stretch; gap: 0.7rem; padding: calc(1.6rem + var(--safe-t)) 0 calc(1rem + var(--safe-b)) var(--safe-l); background: var(--mid);
  }
  .logo { display: grid; place-items: center; margin-bottom: 1.2rem; }
  .tab {
    display: flex; flex-direction: column; align-items: center; gap: 0.3rem; flex: none;
    background: none; border: 0; border-radius: 0; padding: 0.4rem 0; color: var(--muted); font-size: 0.82rem; line-height: 1rem;
  }
  .tab:is(:hover, :active):not(:disabled) { box-shadow: none; }
  @media (hover: hover) { .tab:hover .pill { background: var(--high); } }
  .tab:active .pill { background: var(--high); }
  .tab:focus-visible { outline-offset: -3px; border-radius: 16px; }
  .pill { position: relative; width: 60px; height: 34px; border-radius: 17px; display: grid; place-items: center; }
  .tab[aria-current] { color: var(--text); font-weight: 600; }
  .tab[aria-current] .pill { background: var(--secondary-container); color: var(--on-secondary-container); }
  svg { width: 24px; height: 24px; fill: none; stroke: currentColor; stroke-width: 1.9; stroke-linecap: round; stroke-linejoin: round; }
  .alert {
    position: absolute; top: -2px; right: 6px; min-width: 1.1rem; height: 1.1rem; padding: 0 0.25rem; box-sizing: border-box;
    border-radius: 999px; background: var(--warn); color: var(--bg); font-size: 0.7rem; font-weight: 700; line-height: 1.1rem;
  }
  .links { margin-top: auto; display: grid; gap: 0.2rem; justify-content: center; color: var(--muted); font-size: 0.75rem; }
  .links .dot { width: 0.5rem; height: 0.5rem; margin-right: 0.35rem; background: var(--outline); }
  .links .dot.on { background: var(--primary); }

  /* A phone on its side: the four tabs alone, spread over the height. */
  @media (min-width: 840px) and (max-height: 499px) {
    nav { justify-content: space-evenly; gap: 0; padding-block: calc(0.25rem + var(--safe-t)) max(0.25rem, var(--safe-b)); }
    .logo, .links { display: none; }
  }
  @media (max-width: 839px) {
    nav { inset: auto 0 0 0; width: auto; height: var(--nav-h); flex-direction: row; justify-content: space-around; gap: 0; padding: 0 0 var(--safe-b); overflow: visible; }
    .logo, .links { display: none; }
    .tab { flex: 1; justify-content: center; }
  }
</style>
