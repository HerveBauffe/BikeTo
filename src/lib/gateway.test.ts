import { describe, expect, it } from "vitest";
import { APP_ACTIONS, DEFAULT_APP_TABLE, appActions, appNames, isDefaultAppTable, resolveAppTable } from "./gateway";

describe("the buttons in another app", () => {
  it("shifts gears by default", () => {
    expect(resolveAppTable(undefined)).toEqual(DEFAULT_APP_TABLE);
    expect(isDefaultAppTable(resolveAppTable(undefined))).toBe(true);
    expect(DEFAULT_APP_TABLE.shiftUp).toBe("shiftUp");
    for (const a of Object.values(DEFAULT_APP_TABLE)) expect(APP_ACTIONS.map((x) => x.action)).toContain(a);
  });
  it("keeps a stored table, without what it doesn't know", () => {
    expect(resolveAppTable({ a: "lap", b: "fly", x: "menu" })).toEqual({ a: "lap" });
    expect(isDefaultAppTable({ a: "lap" })).toBe(false);
  });
  it("marks what the connected app doesn't use, once every app has said", () => {
    const tpv = { id: "tpv", version: "1", actions: ["shiftUp" as const] };
    const note = (l: ReturnType<typeof appActions>, a: string | null) => l.find((x) => x.action === a)?.note;
    expect(note(appActions([tpv]), "shiftUp")).toBeUndefined();
    expect(note(appActions([tpv]), "lap")).toBeTruthy();
    expect(note(appActions([tpv]), null)).toBeUndefined();
    expect(note(appActions([tpv, { id: "", version: "", actions: [] }]), "lap")).toBeUndefined();
  });
  it("names the apps", () => {
    expect(appNames([{ id: "", version: "", actions: [] }, { id: "tpv", version: "", actions: [] }])).toBe("an app, tpv");
  });
});
