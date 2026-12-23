import { describe, expect, it } from "vitest";
import { remember, remembered } from "./devices";

function memory(initial?: string) {
  const data = new Map<string, string>(initial === undefined ? [] : [["biketo.devices", initial]]);
  return { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) };
}

describe("remembered devices", () => {
  it("round-trips one device per kind", () => {
    const s = memory();
    expect(remembered(s)).toEqual([]);
    remember("trainer", { address: "AA", name: "KICKR" }, s);
    remember("heartRate", { address: "sim:hr", name: "Simulated HR" }, s);
    remember("trainer", { address: "BB", name: "Other" }, s);
    expect(remembered(s)).toEqual([
      { kind: "trainer", address: "BB", name: "Other" },
      { kind: "heartRate", address: "sim:hr", name: "Simulated HR" },
    ]);
    remember("trainer", null, s);
    expect(remembered(s)).toEqual([{ kind: "heartRate", address: "sim:hr", name: "Simulated HR" }]);
  });

  it("ignores corrupt or partial entries", () => {
    expect(remembered(memory("not json"))).toEqual([]);
    expect(remembered(memory("null"))).toEqual([]);
    expect(remembered(memory('{"trainer":{"address":""},"controller":{"address":"CC","name":"Zwift Ride"},"x":1}'))).toEqual([
      { kind: "controller", address: "CC", name: "Zwift Ride" },
    ]);
  });
});
