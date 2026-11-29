import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import type {
  DiscoverStatePayload,
  PrStyleDistribution,
  PrStyleFacts,
  PrStyleProfile,
} from "../types";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

beforeAll(() => {
  if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();
});

afterAll(() => {
  if (GlobalRegistrator.isRegistered) GlobalRegistrator.unregister();
});

// Static imports evaluate before the DOM globals exist, so the component and
// the stores load after registration.
const { cleanup, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: DiscoverPrStyle } = await import("./DiscoverPrStyle.svelte");
const { discover } = await import("../discover.svelte");

function distribution(overrides: Partial<PrStyleDistribution> = {}): PrStyleDistribution {
  return {
    count: 90,
    mean: 180,
    p25: 40,
    p50: 120,
    p75: 250,
    p90: 600,
    max: 900,
    ...overrides,
  };
}

function profile(overrides: Partial<PrStyleFacts> = {}): PrStyleProfile {
  const facts: PrStyleFacts = {
    project: "devboard/harness",
    forge: "github",
    host: "github.com",
    source: "forge",
    degraded: false,
    unavailable: null,
    selection: "the 100 most recent merged pull requests",
    sample: {
      count: 100,
      limit: 100,
      primary: 92,
      automation: 8,
      automationFamilies: [{ family: "dependabot", count: 8 }],
    },
    window: { from: "2026-08-14T10:00:00Z", to: "2026-11-26T18:00:00Z" },
    size: {
      lines: distribution(),
      additions: distribution({ p50: 80 }),
      deletions: distribution({ p50: 40 }),
      files: distribution({ p25: 2, p50: 5, p75: 11, p90: 20, max: 42 }),
      bands: [
        { label: "1-20 lines", count: 12, share: 0.1333 },
        { label: "21-100 lines", count: 38, share: 0.4222 },
        { label: "101-300 lines", count: 28, share: 0.3111 },
        { label: "301-1,000 lines", count: 9, share: 0.1 },
        { label: ">1,000 lines", count: 3, share: 0.0333 },
      ],
      ceilingLines: 600,
      ceilingFiles: 20,
      counted: 90,
    },
    title: {
      conventional: 88,
      of: 92,
      dominantType: "fix",
      scopes: [{ scope: "discover", count: 30 }],
      medianChars: 64,
      types: [
        { type: "fix", count: 40, share: 0.4348 },
        { type: "feat", count: 30, share: 0.3261 },
        { type: "unconventional", count: 4, share: 0.0435 },
      ],
    },
    description: {
      withBody: 88,
      empty: 4,
      medianLines: 12,
      medianChars: 480,
      openers: [
        { kind: "summary", count: 70 },
        { kind: "problem", count: 22 },
      ],
      headings: [{ heading: "what changed", count: 44 }],
    },
    branch: {
      of: 92,
      withWorkItem: 74,
      prefixes: [{ prefix: "feat", count: 50 }],
    },
    exemplars: [
      {
        number: 2217,
        title: "fix(discover): redesign the glossary page",
        body: "## What changed\n\nThe glossary reads as cards.",
      },
    ],
    ...overrides,
  };
  return {
    schemaVersion: 1,
    freshness: {
      project: "devboard/harness",
      commit: "abc123",
      dirty: false,
      discoveredAt: "2026-11-29T08:50:07.175Z",
    },
    description: "Measured pull-request style.",
    body: "PR style body.",
    facts,
  };
}

function show(prStyle: PrStyleProfile | null, error: string | null = null): HTMLElement {
  discover.state = { prStyle, error } as unknown as DiscoverStatePayload;
  const view = render(DiscoverPrStyle);
  return view.container;
}

afterEach(() => {
  cleanup();
  discover.state = null;
});

test("renders measured distributions, ranked bands, and exemplars", async () => {
  const container = show(profile());
  await tick();
  const text = container.textContent ?? "";

  expect(text).toContain("Measured from 100 merged pull requests, 2026-08-14 → 2026-11-26.");
  expect(text).toContain("Changed lines");
  expect(text).toContain("p25 40");
  expect(text).toContain("p90 600");
  expect(text).toContain("max 900");
  expect(text).toContain("21-100 lines");
  expect(text).toContain("42.2%");
  expect(container.querySelectorAll("[data-distribution]")).toHaveLength(4);
  expect(container.querySelectorAll("[data-band]")).toHaveLength(5);
  expect(container.querySelectorAll("[data-type]")).toHaveLength(3);
  expect(text).toContain("74 of 92 carry a work-item number");
  expect(text).toContain("median lines");
  expect(text).toContain("summary");
  expect(text).toContain("#2217");
  expect(text).toContain("The glossary reads as cards.");
});

test("a distribution without a measurement renders an empty track and n/a", async () => {
  const base = profile();
  base.facts.size.lines = distribution({
    count: 0,
    mean: null,
    p25: null,
    p50: null,
    p75: null,
    p90: null,
    max: null,
  });
  const container = show(base);
  await tick();

  const lines = container.querySelector('[data-distribution="lines"]');
  expect(lines).not.toBeNull();
  expect(lines?.textContent ?? "").toContain("n/a");
  expect(lines?.querySelector(".discover-dist__track--empty")).not.toBeNull();
  expect(lines?.querySelector(".discover-dist__band")).toBeNull();
});

test("keeps the unpublished and degraded states", async () => {
  const unpublished = show(null);
  expect(unpublished.querySelector('[data-testid="discover-pr-style-empty"]')).not.toBeNull();

  const base = profile({ degraded: true, unavailable: "the forge token expired" });
  const degraded = show(base);
  await tick();
  expect(degraded.querySelector('[data-testid="discover-pr-style-degraded"]')?.textContent).toContain(
    "the forge token expired",
  );
});
