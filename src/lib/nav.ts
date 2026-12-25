// The app's destinations and which one a screen belongs to (shown by NavRail).
import type { Screen } from "./stores/router.svelte";

export type NavIcon = "today" | "progress" | "library" | "gear";

export interface Tab { screen: Screen; label: string; icon: NavIcon }

/** In order. The month calendar and Settings open from Today. */
export const TABS: Tab[] = [
  { screen: "home", label: "Today", icon: "today" },
  { screen: "dashboard", label: "Progress", icon: "progress" },
  { screen: "library", label: "Library", icon: "library" },
  { screen: "gear", label: "Gear", icon: "gear" },
];

const PARENT: Partial<Record<Screen, Screen>> = {
  calendar: "home", settings: "home", activity: "home", plan: "home", planGrid: "home", week: "home", strength: "home",
  workout: "library", editor: "library", bike: "gear", component: "gear", block: "dashboard",
};

/** The tab to light for a screen; null where there is no navigation (ride, summary). */
export function activeTab(screen: Screen): Screen | null {
  const tab = PARENT[screen] ?? screen;
  return TABS.some((t) => t.screen === tab) ? tab : null;
}
