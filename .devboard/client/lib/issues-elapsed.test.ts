import { expect, test } from "bun:test";

import { elapsedLabel } from "./issues-elapsed";

/** One fixed clock; every case moves `startedAt` back from it by its age. */
const NOW = Date.parse("2026-11-01T12:00:00Z");

function age(ms: number): string {
  return new Date(NOW - ms).toISOString();
}

test("both variants floor the seconds and agree below an hour", () => {
  expect(elapsedLabel(age(0), NOW, "compact")).toBe("0s");
  expect(elapsedLabel(age(0), NOW, "precise")).toBe("0s");
  expect(elapsedLabel(age(12_000), NOW, "compact")).toBe("12s");
  expect(elapsedLabel(age(12_000), NOW, "precise")).toBe("12s");
  // A run short of its sixtieth second has not reached one minute.
  expect(elapsedLabel(age(59_999), NOW, "compact")).toBe("59s");
  expect(elapsedLabel(age(59_999), NOW, "precise")).toBe("59s");
  expect(elapsedLabel(age(60_000), NOW, "compact")).toBe("1m");
  expect(elapsedLabel(age(60_000), NOW, "precise")).toBe("1m");
  expect(elapsedLabel(age(90_000), NOW, "compact")).toBe("1m");
  expect(elapsedLabel(age(90_000), NOW, "precise")).toBe("1m 30s");
  expect(elapsedLabel(age(3_599_000), NOW, "compact")).toBe("59m");
  expect(elapsedLabel(age(3_599_000), NOW, "precise")).toBe("59m 59s");
});

test("both variants roll an hour into one hour unit", () => {
  expect(elapsedLabel(age(3_600_000), NOW, "compact")).toBe("1h 0m");
  expect(elapsedLabel(age(3_600_000), NOW, "precise")).toBe("1h 0m");
  expect(elapsedLabel(age(3_660_000), NOW, "compact")).toBe("1h 1m");
  expect(elapsedLabel(age(3_660_000), NOW, "precise")).toBe("1h 1m");
  expect(elapsedLabel(age(7_500_000), NOW, "compact")).toBe("2h 5m");
  expect(elapsedLabel(age(7_500_000), NOW, "precise")).toBe("2h 5m");
  expect(elapsedLabel(age(7_510_000), NOW, "compact")).toBe("2h 5m");
  expect(elapsedLabel(age(7_510_000), NOW, "precise")).toBe("2h 5m 10s");
});

test("no wording counts an hour or more in minutes", () => {
  for (const seconds of [3_600, 4_200, 7_500, 7_620, 86_400, 360_000]) {
    for (const granularity of ["compact", "precise"] as const) {
      const label = elapsedLabel(age(seconds * 1000), NOW, granularity);
      expect(label).not.toMatch(/\b(?:[6-9]\d|\d{3,})m\b/);
    }
  }
});

test("a startedAt that is not a date renders verbatim", () => {
  expect(elapsedLabel("yesterday", NOW, "compact")).toBe("yesterday");
  expect(elapsedLabel("yesterday", NOW, "precise")).toBe("yesterday");
});
