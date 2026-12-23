import { describe, expect, it } from "vitest";
import { ago, clock, dateTime, dayMonthYear, hoursMin, km, minutes, num, vsTarget } from "./format";
import { rpeHint, rpeLabel, RPE_VALUES } from "./rpe";

describe("format", () => {
  it("clock", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(65.4)).toBe("1:05");
    expect(clock(3725)).toBe("1:02:05");
    expect(clock(-3)).toBe("0:00");
    expect(clock(null)).toBe("—");
  });
  it("num", () => {
    expect(num(12.345, 1)).toBe("12.3");
    expect(num(null)).toBe("—");
    expect(num(NaN)).toBe("—");
  });
  it("hoursMin", () => {
    expect(hoursMin(55 * 60)).toBe("55 min");
    expect(hoursMin(60 * 60)).toBe("1 h");
    expect(hoursMin(64 * 60 + 20)).toBe("1 h 4 min");
    expect(hoursMin(101 * 60)).toBe("1 h 41 min");
    expect(hoursMin(29)).toBe("0 min");
    expect(hoursMin(-5)).toBe("0 min");
  });

  it("ago", () => {
    const now = new Date(2026, 10, 23, 12, 0).getTime();
    expect(ago(now - 20_000, now)).toBe("just now");
    expect(ago(now - 12 * 60_000, now)).toBe("12 min ago");
    expect(ago(now - 3 * 3_600_000 - 5 * 60_000, now)).toBe("3 h ago");
    expect(ago(new Date(2026, 10, 22, 7, 30).getTime(), now)).toBe("Yesterday 07:30");
    expect(ago(null, now)).toBe("—");
  });
  it("dayMonthYear", () => {
    expect(dayMonthYear(new Date(2026, 7, 25, 9).getTime())).toBe("25 Aug 2026");
  });

  it("minutes", () => {
    expect(minutes(45 * 60)).toBe("45 min");
    expect(minutes(65 * 60)).toBe("1 h 05");
  });
  it("vsTarget", () => {
    expect(vsTarget(200, 205, 10)).toBe("ok");
    expect(vsTarget(180, 205, 10)).toBe("low");
    expect(vsTarget(230, 205, 10)).toBe("high");
    expect(vsTarget(null, 205, 10)).toBeNull();
  });
});

describe("dates", () => {
  const now = new Date(2026, 10, 21, 20, 0).getTime(); // Sat 21 Nov 2026, local time
  it("today / yesterday", () => {
    expect(dateTime(new Date(2026, 10, 21, 18, 5).getTime(), now)).toBe("Today 18:05");
    expect(dateTime(new Date(2026, 10, 20, 7, 30).getTime(), now)).toBe("Yesterday 07:30");
  });
  it("older dates", () => {
    expect(dateTime(new Date(2026, 10, 14, 9, 0).getTime(), now)).toBe("Sat 14 Nov 09:00");
    expect(dateTime(new Date(2025, 0, 3, 9, 0).getTime(), now)).toBe("Fri 3 Jan 2025 09:00");
    expect(dateTime(null, now)).toBe("—");
  });
  it("km", () => {
    expect(km(12345)).toBe("12.3");
    expect(km(null)).toBe("—");
  });
});

describe("rpe", () => {
  it("labels by band", () => {
    expect(RPE_VALUES).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    expect(RPE_VALUES.map(rpeLabel)).toEqual([
      "Very easy", "Very easy", "Easy", "Easy", "Moderate", "Moderate", "Hard", "Hard", "Max effort", "Max effort",
    ]);
    expect(rpeLabel(null)).toBe("Not rated");
    expect(rpeLabel(0)).toBe("Not rated");
    expect(rpeLabel(11)).toBe("Not rated");
    expect(rpeHint(10)).toBe("Nothing left");
    expect(rpeHint(null)).toBe("How hard did it feel?");
  });
});
