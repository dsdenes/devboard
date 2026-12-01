import { describe, expect, test } from "bun:test";
import { compactAge, relativeTime } from "./relative-time";

describe("relative time", () => {
  const started = "2026-10-27T10:00:00.000Z";
  const at = Date.parse(started);

  test("reads a recent start as just now", () => {
    expect(relativeTime(started, at + 5_000)).toBe("just now");
    expect(relativeTime(started, at - 30_000)).toBe("just now");
  });

  test("names the elapsed minutes, hours, and days", () => {
    expect(relativeTime(started, at + 60_000)).toBe("a minute ago");
    expect(relativeTime(started, at + 5 * 60_000)).toBe("5 minutes ago");
    expect(relativeTime(started, at + 3 * 3_600_000)).toBe("3 hours ago");
    expect(relativeTime(started, at + 30 * 3_600_000)).toBe("yesterday");
    expect(relativeTime(started, at + 5 * 86_400_000)).toBe("5 days ago");
  });

  test("returns nothing for a timestamp it cannot read", () => {
    expect(relativeTime("", at)).toBe("");
    expect(relativeTime("not a date", at)).toBe("");
  });
});

describe("compact age", () => {
  const at = Date.parse("2026-10-27T14:03:24.000Z");

  test("reads seconds, minutes, hours, and days at status-line resolution", () => {
    expect(compactAge("2026-10-27T14:03:23.500Z", at)).toBe("just now");
    expect(compactAge("2026-10-27T14:03:22.854Z", at)).toBe("1s ago");
    expect(compactAge("2026-10-27T13:58:24.000Z", at)).toBe("5m ago");
    expect(compactAge("2026-10-27T11:03:24.000Z", at)).toBe("3h ago");
    expect(compactAge("2026-10-24T14:03:24.000Z", at)).toBe("3d ago");
  });

  test("clamps a future timestamp and names an unreadable one", () => {
    expect(compactAge("2026-10-27T14:04:00.000Z", at)).toBe("just now");
    expect(compactAge("not a date", at)).toBe("at an unknown time");
  });
});
