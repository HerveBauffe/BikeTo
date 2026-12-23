import { describe, expect, it } from "vitest";
import { importLabel, historyLine, historyProgress, type HistoryState,
  PULL_BACK_MS, garminBadge, levelLabel, pullHint, readinessLine, reportSummary, shouldSyncAtStart, statusLine, syncLine,
  type GarminStatus, type SyncReport,
} from "./garmin";

const NOW = new Date(2026, 10, 23, 12, 0).getTime();
const MIN = 60_000;

const report = (r: Partial<SyncReport> = {}): SyncReport => ({
  at: NOW, imported: 0, linked: 0, rpeSet: 0, weightKg: null,
  calendar: { created: 0, updated: 0, removed: 0, orphans: 0 }, errors: [], ...r,
});

const status = (s: Partial<GarminStatus> = {}): GarminStatus => ({
  connected: true, displayName: "Jane", authExpired: false, connectedAt: NOW - 10 * 86_400_000,
  lastSyncAt: null, lastResult: null, pushCalendar: true, syncing: false, history: null, historyRunning: false, otherDevice: null, ...s,
});

describe("shouldSyncAtStart", () => {
  it("syncs when never synced or the last sync is over an hour old", () => {
    expect(shouldSyncAtStart(status(), false, NOW)).toBe(true);
    expect(shouldSyncAtStart(status({ lastSyncAt: NOW - 61 * MIN }), false, NOW)).toBe(true);
    expect(shouldSyncAtStart(status({ lastSyncAt: NOW - 30 * MIN }), false, NOW)).toBe(false);
  });
  it("never while riding, disconnected, expired or already syncing", () => {
    expect(shouldSyncAtStart(status(), true, NOW)).toBe(false);
    expect(shouldSyncAtStart(status({ connected: false }), false, NOW)).toBe(false);
    expect(shouldSyncAtStart(status({ authExpired: true }), false, NOW)).toBe(false);
    expect(shouldSyncAtStart(status({ syncing: true }), false, NOW)).toBe(false);
    expect(shouldSyncAtStart(null, false, NOW)).toBe(false);
    expect(shouldSyncAtStart(status({ otherDevice: "Desktop" }), false, NOW)).toBe(false);
  });
});

describe("status and sync lines", () => {
  it("status line", () => {
    expect(statusLine(status())).toBe("Connected as Jane");
    expect(statusLine(status({ displayName: null }))).toBe("Connected");
    expect(statusLine(status({ authExpired: true }))).toBe("Sign-in expired");
    expect(statusLine(status({ connected: false }))).toBe("Not connected");
  });
  it("report summary", () => {
    expect(reportSummary(report())).toBe("nothing new");
    expect(reportSummary(report({ imported: 1, bikesSet: 2 }))).toBe("1 imported, 2 bikes set");
    expect(reportSummary(report({ bikesSet: 1 }))).toBe("1 bike set");
    expect(reportSummary(report({ thresholds: ["FTP 290 W from Garmin"] }))).toBe("FTP 290 W from Garmin");
    expect(reportSummary(report({ imported: 2, weightKg: 66, calendar: { created: 3, updated: 0, removed: 1, orphans: 0 } })))
      .toBe("2 imported, weight 66.0 kg, calendar +3 −1");
    expect(reportSummary(report({ linked: 1, rpeSet: 2, calendar: { created: 0, updated: 4, removed: 0, orphans: 0 } })))
      .toBe("1 matched, 2 RPE, calendar ~4");
    expect(reportSummary(report({ calendar: { created: 1, updated: 0, removed: 0, orphans: 3 } })))
      .toBe("calendar +1, 3 old BikeTo workouts removed");
    expect(reportSummary(report({ calendar: { created: 0, updated: 0, removed: 0, orphans: 1 } })))
      .toBe("1 old BikeTo workout removed");
  });
  it("sync line", () => {
    expect(syncLine(status({ connected: false }), NOW)).toBe("");
    expect(syncLine(status({ otherDevice: "Desktop", lastSyncAt: NOW }), NOW)).toBe("");
    expect(syncLine(status(), NOW)).toBe("Not synced yet");
    expect(syncLine(status({ syncing: true }), NOW)).toBe("Syncing…");
    expect(syncLine(status({ lastSyncAt: NOW - 12 * MIN, lastResult: report({ imported: 2 }) }), NOW))
      .toBe("Last sync 12 min ago: 2 imported");
    expect(syncLine(status({ lastSyncAt: NOW - 3 * 60 * MIN, lastResult: report({ errors: ["Weight: refused"] }) }), NOW))
      .toBe("Last sync 3 h ago, with errors");
  });
  it("pull hint dates 90 days before connecting", () => {
    expect(pullHint(status({ connectedAt: new Date(2026, 7, 25, 12).getTime() + PULL_BACK_MS })))
      .toBe("Pulls all sports since 25 Aug 2026; latest weight replaces the rider weight");
    expect(pullHint(null)).toBe("Pulls all sports from 90 days before connecting; latest weight replaces the rider weight");
  });
});

describe("full history import", () => {
  const h = (p: Partial<HistoryState>): GarminStatus =>
    status({ history: { startedAt: NOW, finishedAt: null, imported: 0, skipped: 0, failed: 0, ...p } });
  it("says where it stands", () => {
    expect(historyLine(status({}))).toBe("");
    expect(historyLine(null)).toBe("");
    expect(historyLine(h({ imported: 9 }))).toBe("Not finished: 9 activities imported so far");
    const at = new Date(2026, 11, 9, 12).getTime();
    expect(historyLine(h({ finishedAt: at, imported: 1204 }))).toBe("Full history imported (9 Dec 2026, 1204 activities)");
    expect(historyLine(h({ finishedAt: at, imported: 1 }))).toBe("Full history imported (9 Dec 2026, 1 activity)");
    expect(historyLine(h({ finishedAt: at }))).toBe("Full history up to date (9 Dec 2026)");
    expect(historyLine(h({ finishedAt: at, imported: 40, failed: 2 }))).toBe("Full history imported (9 Dec 2026, 40 activities, 2 could not be read)");
    expect(historyLine(h({ finishedAt: at, thresholds: 78 }))).toBe("Full history up to date (9 Dec 2026, 78 past FTP and heart rate values)");
    expect(historyLine(h({ finishedAt: at, failed: 1 }))).toBe("Full history up to date (9 Dec 2026, 1 could not be read)");
  });
  it("names the button", () => {
    expect(importLabel(status({}))).toBe("Import full history…");
    expect(importLabel(h({ imported: 9 }))).toBe("Continue the import…");
    expect(importLabel(h({ finishedAt: NOW }))).toBe("Import again…");
  });
  it("progress", () => {
    expect(historyProgress(null)).toEqual({ pct: 0, text: "Starting…" });
    expect(historyProgress({ listed: 350, done: 0, total: 0 })).toEqual({ pct: 0, text: "Reading Garmin's list… 350" });
    expect(historyProgress({ listed: 1840, done: 460, total: 1840 })).toEqual({ pct: 25, text: "460 / 1840" });
  });
});

describe("badges", () => {
  it("badge", () => {
    expect(garminBadge({ source: "garmin", garminId: 5 })).toBe("garmin");
    expect(garminBadge({ source: "app", garminId: 5 })).toBe("onGarmin");
    expect(garminBadge({ source: "fitImport", garminId: null })).toBe(null);
    expect(garminBadge({ source: "app" })).toBe(null);
  });
});

describe("readiness", () => {
  it("level label", () => {
    expect(levelLabel("LOW")).toBe("Low");
    expect(levelLabel("VERY_HIGH")).toBe("Very high");
    expect(levelLabel("")).toBe("");
  });
  it("line", () => {
    expect(readinessLine({ day: "2026-11-23", score: 25, level: "LOW" })).toBe("Garmin readiness 25, Low");
    expect(readinessLine({ day: "2026-11-23", score: 80, level: "" })).toBe("Garmin readiness 80");
  });
});
