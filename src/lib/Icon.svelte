<script module lang="ts">
  export type IconName =
    | "bolt" | "scale" | "heart" | "calendar" | "trainer" | "controller" | "info" | "chevron"
    | "play" | "check" | "plus" | "search" | "more" | "ease" | "watch" | "wrench" | "progress" | "star"
    | "pause" | "next" | "prev" | "stop" | "minus"
    | "left" | "move" | "skip" | "group" | "close"
    | "user" | "bluetooth" | "goal" | "link" | "trash" | "copy" | "grip" | "settings";
</script>

<script lang="ts">
  // The app's line icons (24 px grid, drawn with currentColor).
  let { name, size = 22 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if name === "settings"}
    <path d="M4 7h9M18 7h2M4 17h2M11 17h9M18 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM11 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z" />
  {:else if name === "bolt"}
    <path d="M13 3 5 13.5h6L10 21l8-10.5h-6z" />
  {:else if name === "scale"}
    <rect x="4" y="3.5" width="16" height="17" rx="4" />
    <path d="M8.5 9.5a5 5 0 0 1 7 0" /><path d="M12 13.5l1.6-2.4" /><circle cx="12" cy="14" r="0.6" />
  {:else if name === "heart"}
    <path d="M12 20s-7.5-4.6-7.5-10A4.2 4.2 0 0 1 12 7.6 4.2 4.2 0 0 1 19.5 10c0 5.4-7.5 10-7.5 10z" />
  {:else if name === "calendar"}
    <rect x="4" y="5.5" width="16" height="14.5" rx="3" /><path d="M4 10h16M8.5 3.5v4M15.5 3.5v4" />
  {:else if name === "trainer"}
    <circle cx="12" cy="12" r="7.5" /><path d="M12 12 16 8.5" /><circle cx="12" cy="12" r="1" />
  {:else if name === "controller"}
    <rect x="3.5" y="9" width="17" height="7.5" rx="3.75" /><path d="M8 11.2v3M6.5 12.7h3M16 12.7h.01M18 11.2h.01" />
  {:else if name === "info"}
    <circle cx="12" cy="12" r="9" /><path d="M12 11v5.2" /><circle cx="12" cy="7.9" r="0.6" />
  {:else if name === "chevron"}
    <path d="m9 6 6 6-6 6" />
  {:else if name === "play"}
    <path d="M8 5.2v13.6L19 12z" fill="currentColor" />
  {:else if name === "check"}
    <path d="M5 12.5l4.6 4.6L19.5 7" stroke-width="2.6" />
  {:else if name === "plus"}
    <path d="M12 5v14M5 12h14" stroke-width="2.4" />
  {:else if name === "search"}
    <circle cx="10.5" cy="10.5" r="6" /><path d="M15 15l5 5" />
  {:else if name === "more"}
    <g fill="currentColor"><circle cx="12" cy="5" r="1.2" /><circle cx="12" cy="12" r="1.2" /><circle cx="12" cy="19" r="1.2" /></g>
  {:else if name === "ease"}
    <path d="M12 5v13M6.5 12.5L12 18l5.5-5.5" />
  {:else if name === "watch"}
    <rect x="6.5" y="6.5" width="11" height="11" rx="3.5" /><path d="M9 6.5L9.6 3h4.8l.6 3.5M9 17.5l.6 3.5h4.8l.6-3.5" />
  {:else if name === "wrench"}
    <path d="M14.5 6.2a4.3 4.3 0 0 1 5.3 5.3l-2.6-1.1-2 .1.1-2zM15.3 10.3L6 19.6a1.8 1.8 0 0 1-2.6-2.6l9.3-9.3" />
  {:else if name === "progress"}
    <path d="M3.5 17.5l5.2-6 4.3 3.6 7.5-9" />
  {:else if name === "pause"}
    <path d="M8.5 5.5v13M15.5 5.5v13" stroke-width="4" />
  {:else if name === "next"}
    <path d="M6 5.5v13l9-6.5zM18.5 5.5v13" fill="currentColor" />
  {:else if name === "prev"}
    <path d="M18 5.5v13L9 12zM5.5 5.5v13" fill="currentColor" />
  {:else if name === "stop"}
    <rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor" />
  {:else if name === "minus"}
    <path d="M5 12h14" stroke-width="2.4" />
  {:else if name === "left"}
    <path d="M14.5 5.5 8 12l6.5 6.5" />
  {:else if name === "move"}
    <path d="M5 12h14M13 6l6 6-6 6" />
  {:else if name === "skip"}
    <circle cx="12" cy="12" r="8" /><path d="m6.5 17.5 11-11" />
  {:else if name === "group"}
    <circle cx="9" cy="9" r="3.2" /><path d="M3.5 19c0-3 2.4-5 5.5-5s5.5 2 5.5 5M15.5 6.2a3 3 0 0 1 0 5.6M17 14.4c2.1.6 3.5 2.3 3.5 4.6" />
  {:else if name === "trash"}
    <path d="M5 7h14M10 7V4.5h4V7M7 7l.8 12.5h8.4L17 7M10.5 11v5M13.5 11v5" />
  {:else if name === "copy"}
    <rect x="8.5" y="8.5" width="11" height="11" rx="2.5" /><path d="M5 15.5V7a2.5 2.5 0 0 1 2.5-2.5H15.5" />
  {:else if name === "grip"}
    <g fill="currentColor"><circle cx="9" cy="6" r="1" /><circle cx="15" cy="6" r="1" /><circle cx="9" cy="12" r="1" /><circle cx="15" cy="12" r="1" /><circle cx="9" cy="18" r="1" /><circle cx="15" cy="18" r="1" /></g>
  {:else if name === "user"}
    <circle cx="12" cy="8" r="3.6" /><path d="M5 20c0-3.9 3-6.2 7-6.2s7 2.3 7 6.2" />
  {:else if name === "bluetooth"}
    <path d="M7 7.5 17 16.5 12 21V3l5 4.500L7 16.5" />
  {:else if name === "goal"}
    <circle cx="12" cy="12" r="8" /><circle cx="12" cy="12" r="3.6" />
  {:else if name === "link"}
    <path d="M10 14a4 4 0 0 0 5.7 0l3-3A4 4 0 0 0 13 5.300l-1.2 1.200M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.700l1.2-1.2" />
  {:else if name === "close"}
    <path d="m6 6 12 12M18 6 6 18" />
  {:else if name === "star"}
    <path d="M12 4l2.4 5 5.6.7-4.1 3.8 1.1 5.5-5-2.8-5 2.8 1.1-5.5L4 9.7 9.6 9z" fill="currentColor" />
  {/if}
</svg>
