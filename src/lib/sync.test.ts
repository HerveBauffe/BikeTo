import { describe, expect, it } from "vitest";
import {
  changedData, cleanDeviceName, hostOf, progressPct, reportSummary, restoreSummary, shouldSyncOnFocus, statusLine, syncLine,
  type RestoreReport, type SyncReport, type SyncStatus,
} from "./sync";

const NOW = new Date(2026, 10, 23, 12, 0).getTime();
const MIN = 60_000;

const report = (r: Partial<SyncReport> = {}): SyncReport => ({
  at: NOW, pulled: 0, pushed: 0, fitPulled: 0, fitPushed: 0, merged: 0, errors: [], interrupted: false, ...r,
});

const status = (s: Partial<SyncStatus> = {}): SyncStatus => ({
  configured: true, url: "https://cloud.example.com", user: "jane", folder: "BikeTo", deviceName: "Android tablet",
  lastSyncAt: null, lastResult: null, syncing: false, authFailed: false, ...s,
});

const restore = (r: Partial<RestoreReport> = {}): RestoreReport => ({ records: 0, applied: 0, fit: 0, merged: 0, errors: [], ...r });

describe("shouldSyncOnFocus", () => {
  it("syncs when never synced or the last sync is over 60 s old", () => {
    expect(shouldSyncOnFocus(status(), false, NOW)).toBe(true);
    expect(shouldSyncOnFocus(status({ lastSyncAt: NOW - 61_000 }), false, NOW)).toBe(true);
    expect(shouldSyncOnFocus(status({ lastSyncAt: NOW - 60_000 }), false, NOW)).toBe(false);
    expect(shouldSyncOnFocus(status({ lastSyncAt: NOW - 10_000 }), false, NOW)).toBe(false);
  });
  it("at once when the last sync was cut short", () => {
    const cut = status({ lastSyncAt: NOW - 1_000, lastResult: report({ interrupted: true }) });
    expect(shouldSyncOnFocus(cut, false, NOW)).toBe(true);
    expect(shouldSyncOnFocus(cut, true, NOW)).toBe(false);
  });
  it("never while riding, unconfigured, auth failed or already syncing", () => {
    expect(shouldSyncOnFocus(status(), true, NOW)).toBe(false);
    expect(shouldSyncOnFocus(status({ configured: false }), false, NOW)).toBe(false);
    expect(shouldSyncOnFocus(status({ authFailed: true }), false, NOW)).toBe(false);
    expect(shouldSyncOnFocus(status({ syncing: true }), false, NOW)).toBe(false);
    expect(shouldSyncOnFocus(null, false, NOW)).toBe(false);
  });
});

describe("hostOf", () => {
  it("takes the host of a URL, with or without a scheme", () => {
    expect(hostOf("https://cloud.example.com")).toBe("cloud.example.com");
    expect(hostOf("https://cloud.example.com/remote.php/dav/files/jane/")).toBe("cloud.example.com");
    expect(hostOf("http://192.168.1.10:8080/dav")).toBe("192.168.1.10:8080");
    expect(hostOf("  cloud.example.com/nextcloud ")).toBe("cloud.example.com");
  });
  it("empty for nothing", () => {
    expect(hostOf(null)).toBe("");
    expect(hostOf("")).toBe("");
  });
});

describe("status, report and sync lines", () => {
  it("status line", () => {
    expect(statusLine(status())).toBe("Synced with cloud.example.com as jane, BikeTo");
    expect(statusLine(status({ user: null, folder: null }))).toBe("Synced with cloud.example.com");
    expect(statusLine(status({ configured: false }))).toBe("Not set up");
    expect(statusLine(null)).toBe("Not set up");
  });
  it("report summary", () => {
    expect(reportSummary(report())).toBe("nothing new");
    expect(reportSummary(report({ pulled: 12, pushed: 4 }))).toBe("12 pulled, 4 pushed");
    expect(reportSummary(report({ pushed: 1, fitPushed: 1 }))).toBe("1 pushed, 1 FIT file");
    expect(reportSummary(report({ fitPulled: 2, fitPushed: 1, merged: 1 }))).toBe("3 FIT files, 1 merged");
  });
  it("sync line", () => {
    expect(syncLine(status({ configured: false }), NOW)).toBe("");
    expect(syncLine(status(), NOW)).toBe("Not synced yet");
    expect(syncLine(status({ syncing: true }), NOW)).toBe("Syncing…");
    const stopped = status({ lastSyncAt: NOW - 3 * MIN, lastResult: { ...report({ pulled: 12 }), stopped: true } });
    expect(syncLine(stopped, NOW)).toBe("Stopped 3 min ago. Sync now goes on from there");
    expect(shouldSyncOnFocus(stopped, false, NOW)).toBe(false);
    expect(syncLine(status({ authFailed: true, lastSyncAt: NOW - 3 * MIN }), NOW)).toBe("Wrong password");
    expect(syncLine(status({ lastSyncAt: NOW - 3 * MIN, lastResult: report({ pulled: 12, pushed: 4 }) }), NOW))
      .toBe("Last sync 3 min ago: 12 pulled, 4 pushed");
    expect(syncLine(status({ lastSyncAt: NOW - 2 * 60 * MIN, lastResult: report({ errors: ["Push: 507"] }) }), NOW))
      .toBe("Last sync 2 h ago, with errors");
    expect(syncLine(status({ lastSyncAt: NOW - 10_000 }), NOW)).toBe("Last sync just now");
  });
});

describe("changedData", () => {
  it("only pulls, merges and fetched FIT files reload the screens", () => {
    expect(changedData(null)).toBe(false);
    expect(changedData(report({ pushed: 5, fitPushed: 2 }))).toBe(false);
    expect(changedData(report({ pulled: 1 }))).toBe(true);
    expect(changedData(report({ merged: 1 }))).toBe(true);
    expect(changedData(report({ fitPulled: 1 }))).toBe(true);
  });
});

describe("small helpers", () => {
  it("progress percent", () => {
    expect(progressPct(null)).toBe(0);
    expect(progressPct({ done: 0, total: 0 })).toBe(0);
    expect(progressPct({ done: 21, total: 84 })).toBe(25);
    expect(progressPct({ done: 90, total: 84 })).toBe(100);
  });
  it("device name: 1–40 chars, trimmed", () => {
    expect(cleanDeviceName("  Desk PC ")).toBe("Desk PC");
    expect(cleanDeviceName("   ")).toBe(null);
    expect(cleanDeviceName("x".repeat(40))).toBe("x".repeat(40));
    expect(cleanDeviceName("x".repeat(41))).toBe(null);
  });
});

describe("restoreSummary", () => {
  it("says what was applied", () => {
    expect(restoreSummary(restore({ records: 40, applied: 12, fit: 2, merged: 1 }))).toBe("Restored 12 of 40 records, 2 FIT files, 1 merged");
    expect(restoreSummary(restore({ records: 1, applied: 1 }))).toBe("Restored 1 of 1 record");
  });
  it("nothing newer", () => {
    expect(restoreSummary(restore({ records: 40 }))).toBe("Nothing newer in this backup (40 records)");
    expect(restoreSummary(restore({ records: 40, fit: 1 }))).toBe("No newer records (40 records read), 1 FIT file");
  });
  it("counts errors", () => {
    expect(restoreSummary(restore({ records: 3, applied: 2, errors: ["a.json: bad", "b.json: bad"] })))
      .toBe("Restored 2 of 3 records; 2 errors");
  });
});
