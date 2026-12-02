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
      rationale: "Why",
      files: ["src/a.ts"],
      accepted: false,
    },
  ];
});

afterEach(() => {
  cleanup();
  flow.decisions = [];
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
      rationale: "Why",
      files: ["src/a.ts"],
      accepted: true,
    },
  ];

  mount();

  const button = document.querySelector('[data-testid="flow-decision-accept"]');
  expect(button?.textContent?.trim()).toBe("Unaccept");
  expect(button?.getAttribute("aria-pressed")).toBe("true");
});
