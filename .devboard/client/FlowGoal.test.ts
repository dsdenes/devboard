import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist.
const { cleanup, render } = await import("@testing-library/svelte");
const { default: FlowGoal } = await import("./FlowGoal.svelte");
const { default: FlowImplementation } = await import("./FlowImplementation.svelte");
const { flow } = await import("./lib/flow.svelte");

beforeEach(() => {
  flow.sessionId = "flow-1";
  flow.status = "idle";
  flow.goal = "";
  flow.goalBrief = "";
  flow.goalCreation = null;
  flow.goalCreationStartedAt = null;
  flow.decisionBoard = "";
  flow.activity = [];
  flow.files = [];
  flow.decisions = [];
  flow.steering = [];
  flow.checkpoints = [];
  flow.blockers = [];
  flow.verification = null;
  flow.pr = null;
  flow.prError = null;
  flow.leftover = null;
  flow.question = null;
  flow.conversation = null;
  flow.steeringDraft = "";
});

afterEach(() => {
  cleanup();
});

test("the goal page shows the session goal text exactly", () => {
  flow.goal = "Ship the split view.\nKeep every Flow capability.\n  Indented line.";

  render(FlowGoal);

  const goal = document.querySelector('[data-testid="flow-goal-text"]');
  expect(goal?.textContent).toBe(flow.goal);
  expect(document.querySelector('[data-testid="flow-goal-state"]')?.textContent?.trim()).toBe(
    "Saved",
  );
});

test("the goal page hosts the elaborate control and a live interview", () => {
  flow.goalCreation = {
    activity: ["The interview is running."],
    question: { id: "gq", message: "Which scope?", options: [] },
  };

  render(FlowGoal);

  expect(document.querySelector('[data-testid="elaborate-flow-goal"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-active"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-question"]')?.textContent).toContain(
    "Which scope?",
  );
  expect(document.querySelector('[data-testid="flow-answer-input"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="cancel-flow-goal"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-activity"]')?.textContent).toContain(
    "The interview is running.",
  );
});

test("an empty goal page offers onboarding and the brief", () => {
  render(FlowGoal);

  expect(document.querySelector('[data-testid="flow-goal-onboarding"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-brief"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-state"]')?.textContent?.trim()).toBe(
    "No goal yet",
  );
});

test("a restoring goal page offers no editing control", () => {
  flow.status = "restoring";

  render(FlowGoal);

  expect(document.querySelector('[data-testid="flow-goal-state"]')?.textContent?.trim()).toBe(
    "Restoring",
  );
  expect(document.querySelector('[data-testid="flow-restoring"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-brief"]')).toBeNull();
  expect(
    (document.querySelector('[data-testid="elaborate-flow-goal"]') as HTMLButtonElement).disabled,
  ).toBe(true);
});

test("the implementation page keeps the goal off its own page", () => {
  flow.goal = "A goal the implementation page must never show.";
  flow.goalCreation = {
    activity: ["An interview line."],
    question: { id: "gq", message: "Which scope?", options: [] },
  };

  render(FlowImplementation, {
    props: { openDecision: () => {}, openFile: () => {}, openCheckpoint: () => {} },
  });

  const text = document.body.textContent ?? "";
  expect(text).not.toContain("A goal the implementation page must never show.");
  expect(text).not.toContain("Which scope?");
  expect(text).not.toContain("An interview line.");
  expect(document.querySelector('[data-testid="flow-goal"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-brief"]')).toBeNull();
  expect(document.querySelector('[data-testid="elaborate-flow-goal"]')).toBeNull();
});
