import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// The component and the testing library mount into the window happy-dom
// registers above, so they load after registration.
const { cleanup, render, waitFor } = await import("@testing-library/svelte");
const { default: GoalWorkspace } = await import("./GoalWorkspace.svelte");
const { goal, goalSkills } = await import("../goal.svelte");

/** The console tab that holds the lifecycle panel and its stage track. */
const OVERVIEW = {
  id: "overview",
  kind: "overview",
  resourceId: "overview",
  title: "Implementation",
};

beforeEach(() => {
  goal.records = [];
  goal.next = null;
  goal.goalText = "";
  goal.goalReady = true;
  goal.creationActive = false;
  goal.revisionActive = false;
  goalSkills.skillsPrepActive = false;
  goal.runFile = null;
  goal.runTitle = null;
  goal.runState = "idle";
  goal.manualRunActive = false;
  goal.lifecycle = { stage: "goal", pass: 1, work: null, paused: false };
  goal.lifecycleSeen = false;
  goal.resetArmed = false;
  goal.resetting = false;
  goal.resetStatus = null;
  goal.estimate = null;
  goalSkills.skills = [];
});

afterEach(() => cleanup());

function consoleView() {
  const props = { tab: OVERVIEW, openTab: () => undefined, closeTab: () => undefined };
  return render(GoalWorkspace, { props });
}

test("the progress area appears only on the Implementation page, above Lifecycle", () => {
  const console = consoleView();
  const area = console.getByTestId("goal-progress");
  expect(area.nextElementSibling).toBe(console.getByTestId("lifecycle"));
  expect(area.textContent).toContain("Not estimated yet");
  expect(console.queryByTestId("goal-progress-percent")).toBeNull();
  expect(console.queryByTestId("goal-progress-bar")).toBeNull();
  cleanup();

  const empty = render(GoalWorkspace, {
    props: { tab: null, openTab: () => undefined, closeTab: () => undefined },
  });
  expect(empty.queryByTestId("goal-progress")).toBeNull();
});

test("the fixture estimate is displayed verbatim with a matching progressbar", async () => {
  const view = consoleView();

  goal.handleEvent({
    type: "goalEstimate",
    estimate: {
      summary: "About a quarter of the goal is delivered.",
      percent: 25,
      pass: 3,
    },
  });

  await waitFor(() =>
    expect(view.getByTestId("goal-progress-summary").textContent?.trim()).toBe(
      "About a quarter of the goal is delivered.",
    ),
  );
  expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("25%");
  const bar = view.getByTestId("goal-progress-bar");
  expect(bar.getAttribute("role")).toBe("progressbar");
  expect(bar.getAttribute("aria-valuenow")).toBe("25");
  expect(bar.getAttribute("aria-valuemin")).toBe("0");
  expect(bar.getAttribute("aria-valuemax")).toBe("100");
  expect(view.getByTestId("goal-progress-pass").textContent).toContain("pass 3");
});

test("a lower later estimate replaces a higher one", async () => {
  const view = consoleView();
  goal.handleEvent({
    type: "goalEstimate",
    estimate: { summary: "A quarter is delivered.", percent: 25, pass: 1 },
  });
  await waitFor(() => expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("25%"));

  goal.handleEvent({
    type: "goalEstimate",
    estimate: { summary: "Less is delivered than before.", percent: 15, pass: 2 },
  });

  await waitFor(() => expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("15%"));
  expect(view.getByTestId("goal-progress-bar").getAttribute("aria-valuenow")).toBe("15");
  expect(view.getByTestId("goal-progress-pass").textContent).toContain("pass 2");
});

test("a failed pass keeps the last estimate and the pass that produced it", async () => {
  const view = consoleView();
  goal.handleEvent({
    type: "goalEstimate",
    estimate: { summary: "Half of the goal is delivered.", percent: 50, pass: 4 },
  });
  await waitFor(() => expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("50%"));

  // A failed pass reports no estimate; the server sends no replacement, so the
  // page keeps the pair and names the pass that produced it.
  goal.handleEvent({ type: "error", message: "The generation pass failed." });

  expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("50%");
  expect(view.getByTestId("goal-progress-summary").textContent?.trim()).toBe(
    "Half of the goal is delivered.",
  );
  expect(view.getByTestId("goal-progress-pass").textContent).toContain("pass 4");
});

test("a replaced goal returns the area to Not estimated yet", async () => {
  const view = consoleView();
  goal.handleEvent({
    type: "goalEstimate",
    estimate: { summary: "Most of the old goal is delivered.", percent: 80, pass: 5 },
  });
  await waitFor(() => expect(view.getByTestId("goal-progress-percent").textContent?.trim()).toBe("80%"));

  goal.handleEvent({
    type: "goalCreationStopped",
    completed: true,
    text: "# A new goal\n\nThe old estimate no longer applies.",
  });

  await waitFor(() => expect(view.getByTestId("goal-progress-empty").textContent).toContain("Not estimated yet"));
  expect(goal.estimate).toBeNull();
  expect(view.queryByTestId("goal-progress-percent")).toBeNull();
});
