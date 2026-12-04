import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// The component and the testing library mount into the window happy-dom
// registers above, so they load after registration.
const { cleanup, render, waitFor } = await import("@testing-library/svelte");
const { default: GoalWorkspace } = await import("./GoalWorkspace.svelte");
const { goal, goalSkills } = await import("../goal.svelte");

/** The console tab whose header holds the lifecycle controls. */
const OVERVIEW = {
  id: "overview",
  kind: "overview",
  resourceId: "overview",
  title: "Implementation",
};

/** A lifecycle frame reporting an implementation pass in flight. */
const RUNNING = {
  type: "lifecycleState",
  stage: "implementation",
  pass: 1,
  work: null,
  paused: false,
};

/** The idle lifecycle the reset's completion broadcast reports. */
const IDLE = { type: "lifecycleState", stage: "goal", pass: 1, work: null, paused: false };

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
  goalSkills.skills = [];
});

afterEach(() => cleanup());

function consoleView() {
  const props = { tab: OVERVIEW, openTab: () => undefined, closeTab: () => undefined };
  return render(GoalWorkspace, { props });
}

test("an idle lifecycle frame after an implementation frame offers Start again", async () => {
  const view = consoleView();

  goal.handleEvent(RUNNING);
  expect(goal.lifecycleSeen).toBe(true);
  await waitFor(() =>
    expect(view.getByTestId("lifecycle-control").textContent).toBe("Stop implementation"),
  );

  // The reset finished and the server reported its idle lifecycle: nothing is
  // in flight, so the header may not keep the lifecycle active.
  goal.handleEvent(IDLE);
  expect(goal.lifecycleSeen).toBe(false);
  expect(goal.lifecycleActive).toBe(false);
  await waitFor(() =>
    expect(view.getByTestId("lifecycle-control").textContent).toBe("Start implementation"),
  );
});

test("a completed reset reports its commit without a reload", async () => {
  const view = consoleView();
  goal.handleEvent(RUNNING);
  await waitFor(() =>
    expect(view.getByTestId("lifecycle-control").textContent).toBe("Stop implementation"),
  );

  goal.handleEvent({ type: "implementationResetStarted" });
  goal.handleEvent({
    type: "implementationResetStopped",
    completed: true,
    commit: "abc1234",
  });
  // The reset owns this frame: every page hears the pass is back at goal.
  goal.handleEvent(IDLE);

  expect(goal.resetStatus).toBe("Reset committed as abc1234.");
  await waitFor(() =>
    expect(view.getByTestId("reset-status").textContent).toBe("Reset committed as abc1234."),
  );
  await waitFor(() =>
    expect(view.getByTestId("lifecycle-control").textContent).toBe("Start implementation"),
  );
});
