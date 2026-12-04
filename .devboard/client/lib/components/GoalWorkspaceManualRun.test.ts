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

/** The ADR the paused lifecycle was processing when the manual run started. */
const LIFECYCLE_RECORD = {
  file: "0007-lifecycle.md",
  title: "Lifecycle record",
  status: "Accepted",
  pending: true,
  summary: "Summary",
};

/** The implementation pass that paused itself for the manual run. */
const PAUSED_LIFECYCLE = {
  type: "lifecycleState",
  stage: "implementation",
  pass: 2,
  work: { kind: "adr", id: LIFECYCLE_RECORD.file },
  paused: true,
};

/** The frame a single-record run emits when it takes over from the lifecycle. */
const MANUAL_RUN = {
  type: "runStarted",
  file: "0009-manual.md",
  title: "Manual record",
  action: "resolving",
  manual: true,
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
  goalSkills.skills = [];
});

afterEach(() => cleanup());

function consoleView() {
  const props = { tab: OVERVIEW, openTab: () => undefined, closeTab: () => undefined };
  return render(GoalWorkspace, { props });
}

function commandText(view: { container: HTMLElement }, command: string): string | null {
  const control = view.container.querySelector(`[data-command="${command}"]`);
  return control?.textContent?.trim() ?? null;
}

test("a manual run keeps the header's Stop and Resume controls", async () => {
  const view = consoleView();
  goal.records = [LIFECYCLE_RECORD];

  goal.handleEvent(PAUSED_LIFECYCLE);
  // A paused lifecycle is live work of its own until the manual run starts.
  await waitFor(() => expect(commandText(view, "goal.lifecycle.toggle")).toBe("Stop implementation"));
  expect(commandText(view, "goal.lifecycle.resume")).toBe("Resume");

  goal.handleEvent(MANUAL_RUN);
  expect(goal.lifecycleActive).toBe(true);
  expect(goal.manualRunLive).toBe(true);

  // The header reads the lifecycle frame, not the manual run: it still offers
  // the lifecycle's Stop and the paused lifecycle's Resume.
  await waitFor(() => expect(commandText(view, "goal.lifecycle.toggle")).toBe("Stop implementation"));
  expect(commandText(view, "goal.lifecycle.resume")).toBe("Resume");
});

test("a paused lifecycle with no manual run offers Resume in the header", async () => {
  const view = consoleView();
  goal.records = [LIFECYCLE_RECORD];

  goal.handleEvent(PAUSED_LIFECYCLE);

  await waitFor(() => expect(commandText(view, "goal.lifecycle.resume")).toBe("Resume"));
  expect(commandText(view, "goal.lifecycle.pause")).toBeNull();
});
