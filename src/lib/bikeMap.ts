// The Gear screen's bike map: which drawn part shows which component, and how worn it is.
import { componentTree, worstTask, type ComponentView, type GearOverview, type TaskView } from "./wear";

export type MapPart = "rearTyre" | "frontTyre" | "chain" | "cassette" | "chainring" | "barTape" | "saddle";
/** `none`: not listed on the bike, or without a maintenance task. */
export type Wear = "due" | "over" | "under" | "none";
export interface PartWear { wear: Wear; component: ComponentView | null; task: TaskView | null }

export const MAP_PARTS: MapPart[] = ["rearTyre", "frontTyre", "chain", "cassette", "chainring", "barTape", "saddle"];

export function wearOf(t: TaskView | null): Wear {
  if (!t) return "none";
  if (t.status === "due" || t.status === "overdue") return "due";
  return t.progress > 0.5 ? "over" : "under";
}

/** Where a component is drawn. A tyre that says neither front nor rear, itself or in its wheel, is drawn at both ends. */
export function partsOf(c: Pick<ComponentView, "kind" | "name" | "path">): MapPart[] {
  switch (c.kind) {
    case "chain": case "cassette": case "chainring": case "barTape": case "saddle": return [c.kind];
    case "tyre": {
      const at = (s: string): MapPart[] => (/\bfront\b/i.test(s) ? ["frontTyre"] : /\b(rear|back)\b/i.test(s) ? ["rearTyre"] : []);
      const own = at(c.name);
      if (own.length) return own;
      // The bike's own name comes first in the path: only the parts after it say where this is.
      const wheel = at(c.path.split(" › ").slice(1).join(" "));
      return wheel.length ? wheel : ["rearTyre", "frontTyre"];
    }
    default: return [];
  }
}

/** Every drawn part of a bike with its most worn component. */
export function bikeWear(o: Pick<GearOverview, "components" | "tasks">, bikeId: string): Record<MapPart, PartWear> {
  const out = Object.fromEntries(MAP_PARTS.map((p) => [p, { wear: "none", component: null, task: null }])) as Record<MapPart, PartWear>;
  for (const { c } of componentTree(o.components, { bike: bikeId })) {
    const task = worstTask(o.tasks, { component: c.id });
    for (const p of partsOf(c)) {
      const now = out[p];
      if (!now.component || (task?.progress ?? -1) > (now.task?.progress ?? -1)) out[p] = { wear: wearOf(task), component: c, task };
    }
  }
  return out;
}

/** The drawn part to name on the map: the most worn one that is due. */
export function duePart(w: Record<MapPart, PartWear>): MapPart | null {
  let best: MapPart | null = null;
  for (const p of MAP_PARTS) if (w[p].wear === "due" && (!best || w[p].task!.progress > w[best].task!.progress)) best = p;
  return best;
}
