import { describe, expect, test } from "bun:test";
import { relativeTime } from "./relative-time";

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
