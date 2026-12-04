import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist.
const { cleanup, render } = await import("@testing-library/svelte");
const { default: FlowDecisions } = await import("./FlowDecisions.svelte");
const { flow } = await import("../flow.svelte");

beforeEach(() => {
  flow.decisions = [
    {
      id: "d1",
      category: "contract",
      concept: "One decision",
      summary: "One summary",
      files: ["src/a.ts"],
      accepted: false,
    },
  ];
});

afterEach(() => {
  cleanup();
  flow.decisions = [];
  flow.files = [];
  flow.status = "none";
});

function mount(): void {
  render(FlowDecisions, { props: { openDecision: () => {} } });
}

test("an open decision offers an Accept button instead of a checkbox", () => {
  mount();

  const button = document.querySelector('[data-testid="flow-decision-accept"]');
  expect(button?.textContent?.trim()).toBe("Accept");
  expect(button?.getAttribute("aria-pressed")).toBe("false");
  expect(document.querySelector('[data-testid="flow-decision"] input[type="checkbox"]')).toBeNull();
});

test("an accepted decision flips the same button to Unaccept", () => {
  flow.decisions = [
    {
      id: "d1",
      category: "contract",
      concept: "One decision",
      summary: "One summary",
      files: ["src/a.ts"],
      accepted: true,
    },
  ];

  mount();

  const button = document.querySelector('[data-testid="flow-decision-accept"]');
  expect(button?.textContent?.trim()).toBe("Unaccept");
  expect(button?.getAttribute("aria-pressed")).toBe("true");
});

test("a decision row renders its concept and never a changed-file path", () => {
  flow.decisions = [
    {
      id: "d1",
      category: "contract",
      concept: "Application contract",
      summary: "The application's observable contract changed.",
      files: ["src/app.ts", "docs/contract.md"],
      accepted: false,
    },
  ];

  mount();

  const rows = document.querySelectorAll('[data-testid="flow-decision"]');
  expect(rows).toHaveLength(1);
  const text = rows[0]?.textContent ?? "";
  expect(text).toContain("Application contract");
  expect(text).not.toContain("src/app.ts");
  expect(text).not.toContain("docs/contract.md");
  expect(
    document.querySelector('[data-testid="flow-decisions-classification-notice"]'),
  ).toBeNull();
  // One review control set belongs to the concept, never to a file inside it.
  for (const id of ["flow-decision-accept", "flow-decision-discuss", "flow-decision-refuse"]) {
    expect(document.querySelectorAll(`[data-testid="${id}"]`)).toHaveLength(1);
  }
});

test("a change with no decision list yet shows a classifying notice and no row", () => {
  flow.status = "idle";
  flow.files = [
    { path: "src/app.ts", status: "modified", insertions: 1, deletions: 0, diff: "" },
  ];
  flow.decisions = [];

  mount();

  expect(document.querySelectorAll('[data-testid="flow-decision"]')).toHaveLength(0);
  expect(document.querySelector('[data-testid="flow-decisions-classifying"]')?.textContent).toContain(
    "Classifying",
  );
  expect(document.body.textContent ?? "").not.toContain("src/app.ts");
});

test("one unclassified decision carries the change beside the classification notice", () => {
  flow.decisions = [
    {
      id: "u1",
      category: "structure",
      concept: "Unclassified changes",
      summary: "These changes fall outside the classified concepts.",
      files: ["src/app.ts", "src/config.json"],
      accepted: false,
    },
  ];

  mount();

  expect(document.querySelectorAll('[data-testid="flow-decision"]')).toHaveLength(1);
  const text = document.querySelector('[data-testid="flow-decisions-list"]')?.textContent ?? "";
  expect(text).toContain("Unclassified changes");
  expect(text).not.toContain("src/app.ts");
  expect(
    document.querySelector('[data-testid="flow-decisions-classification-notice"]')?.textContent,
  ).toContain("could not classify");
});
