import { describe, expect, test } from "bun:test";
import {
  commandAlias,
  implementedTiers,
  observedTexts,
  pyramidTiers,
  technologyName,
} from "./discover-format";
import type { Leaf } from "./types";

describe("test levels", () => {
  const levels: Leaf = {
    value: [
      { level: "contract", tests: "0", happyPath: "0", command: "npm run test:contract" },
      { level: "unit", tests: "118", happyPath: "92", command: "npm run test:unit" },
      { level: "integration", tests: "4", happyPath: "1", command: "node --test" },
    ],
    evidence: ["package.json"],
    confidence: "observed",
  };

  test("lists a level only when it carries a test", () => {
    expect(pyramidTiers(levels).map((tier) => tier.level)).toEqual([
      "unit",
      "integration",
      "contract",
    ]);
    expect(implementedTiers(pyramidTiers(levels)).map((tier) => tier.level)).toEqual([
      "unit",
      "integration",
    ]);
  });

  test("keeps an unparsable count out of the implemented levels", () => {
    const unknown: Leaf = {
      value: [{ level: "unit", tests: "unknown" }],
      evidence: ["package.json"],
      confidence: "observed",
    };
    expect(implementedTiers(pyramidTiers(unknown))).toEqual([]);
  });

  test("prefers the manifest's declaration for a recorded command", () => {
    const aliases = [
      { command: "node --test test/*.test.js", alias: "npm test" },
      { command: "node --test test/unit/*.js", alias: "npm run test:unit" },
    ];
    expect(commandAlias(aliases, "node --test test/*.test.js")).toBe("npm test");
    expect(commandAlias(aliases, " node  --test   test/unit/*.js ")).toBe("npm run test:unit");
    expect(commandAlias(aliases, "pytest tests")).toBe("pytest tests");
    expect(commandAlias(undefined, "pytest tests")).toBe("pytest tests");
  });
});

describe("observed text lists", () => {
  test("drops the empty-observed sentinel and the blank entries around it", () => {
    const leaf: Leaf = {
      value: ["Redis 7", "   ", "None detected."],
      evidence: ["package.json"],
      confidence: "observed",
    };
    expect(observedTexts(leaf, technologyName)).toEqual(["Redis"]);
  });

  test("de-duplicates after the display name, so two versions name one entry", () => {
    const leaf: Leaf = {
      value: ["TypeScript 5.4", "TypeScript"],
      evidence: ["package.json"],
      confidence: "declared",
    };
    expect(observedTexts(leaf, technologyName)).toEqual(["TypeScript"]);
  });

  test("keeps every entry of a list that carries real names", () => {
    const leaf: Leaf = {
      value: ["src/shared", "src/orders"],
      evidence: ["."],
      confidence: "observed",
    };
    expect(observedTexts(leaf)).toEqual(["src/shared", "src/orders"]);
  });

  test("an observed empty list yields no entry", () => {
    const leaf: Leaf = { value: [], evidence: ["."], confidence: "observed" };
    expect(observedTexts(leaf)).toEqual([]);
  });

  test("an absent, unknown, or non-list leaf yields no entry", () => {
    expect(observedTexts(undefined)).toEqual([]);
    expect(
      observedTexts({ value: null, evidence: ["."], confidence: "unknown" }),
    ).toEqual([]);
    expect(observedTexts({ value: "Redis", evidence: ["."], confidence: "observed" })).toEqual([]);
  });
});

describe("technology names", () => {
  test("drops a trailing version number from a stack or platform entry", () => {
    expect(technologyName("PostgreSQL 15")).toBe("PostgreSQL");
    expect(technologyName("PHP 8.4")).toBe("PHP");
    expect(technologyName("Node.js 24.22.1")).toBe("Node.js");
    expect(technologyName("Tailwind CSS v4.3.3")).toBe("Tailwind CSS");
  });

  test("drops a prerelease or build suffix with the version", () => {
    expect(technologyName("Bun 1.2.0-beta.1")).toBe("Bun");
    expect(technologyName("Vite 5.0.0+build.7")).toBe("Vite");
  });

  test("keeps a name whose digits are part of the name", () => {
    expect(technologyName("Log4j")).toBe("Log4j");
    expect(technologyName("HTTP/2")).toBe("HTTP/2");
    expect(technologyName("Alpine Linux")).toBe("Alpine Linux");
  });

  test("trims surrounding whitespace and keeps a bare version intact", () => {
    expect(technologyName("  Redis 7  ")).toBe("Redis");
    expect(technologyName("15")).toBe("15");
  });
});
