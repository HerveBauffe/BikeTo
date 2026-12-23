import { describe, expect, it } from "vitest";
import { bikeWear, duePart, partsOf, wearOf } from "./bikeMap";
import type { ComponentView, TaskView } from "./wear";

const comp = (id: string, kind: ComponentView["kind"], name: string, parent: ComponentView["parent"] = { bike: "b" }, path = "Road bike") =>
  ({ id, kind, name, parent, path, retiredAt: null }) as ComponentView;
const task = (id: string, progress: number, status: TaskView["status"] = "ok") =>
  ({ id: `t${id}${progress}`, target: { component: id }, progress, status }) as TaskView;

describe("partsOf", () => {
  it("places tyres by their name, then their wheel, else at both ends", () => {
    expect(partsOf({ kind: "tyre", name: "Front GP5000", path: "Road bike" })).toEqual(["frontTyre"]);
    expect(partsOf({ kind: "tyre", name: "GP5000", path: "Road bike › Rear wheel" })).toEqual(["rearTyre"]);
    expect(partsOf({ kind: "tyre", name: "Rear tyre", path: "Road bike" })).toEqual(["rearTyre"]);
    expect(partsOf({ kind: "tyre", name: "GP5000", path: "Road bike" })).toEqual(["rearTyre", "frontTyre"]);
  });
  it("ignores a bike whose own name says front or rear", () => {
    expect(partsOf({ kind: "tyre", name: "GP5000", path: "Rear-rack bike" })).toEqual(["rearTyre", "frontTyre"]);
  });
  it("draws only the parts of the map", () => {
    expect(partsOf({ kind: "chain", name: "Chain", path: "" })).toEqual(["chain"]);
    expect(partsOf({ kind: "brakePads", name: "Pads", path: "" })).toEqual([]);
  });
});

describe("bikeWear", () => {
  it("says due, over half, under half or nothing", () => {
    expect(wearOf(task("c", 0.99, "due"))).toBe("due");
    expect(wearOf(task("c", 0.95, "soon"))).toBe("over");
    expect(wearOf(task("c", 0.5))).toBe("under");
    expect(wearOf(null)).toBe("none");
  });
  it("finds nested parts, keeps the worst task and skips other bikes and spares", () => {
    const o = {
      components: [
        comp("w", "wheel", "Rear wheel"),
        comp("t", "tyre", "GP5000", { component: "w" }, "Road bike › Rear wheel"),
        comp("c", "chain", "Chain"),
        comp("s", "chain", "Spare chain", null, ""),
        comp("x", "saddle", "Saddle", { bike: "other" }, "Other"),
      ],
      tasks: [task("c", 0.2), task("c", 1.1, "overdue"), task("t", 0.6), task("s", 1.5, "overdue"), task("x", 0.9)],
    };
    const w = bikeWear(o, "b");
    expect(w.chain).toMatchObject({ wear: "due", component: { id: "c" }, task: { progress: 1.1 } });
    expect(w.rearTyre.wear).toBe("over");
    expect(w.frontTyre).toEqual({ wear: "none", component: null, task: null });
    expect(w.saddle.wear).toBe("none");
    expect(duePart(w)).toBe("chain");
    expect(duePart(bikeWear({ components: o.components, tasks: [] }, "b"))).toBeNull();
  });
});
