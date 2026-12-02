import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

const { cleanup, fireEvent, render, waitFor } = await import("@testing-library/svelte");
const { default: GoalWorkspace } = await import("./GoalWorkspace.svelte");
const { connection } = await import("../connection.svelte");
const { goal, goalSkills } = await import("../goal.svelte");

const OVERVIEW = {
  id: "overview",
  kind: "overview",
  resourceId: "overview",
  title: "Implementation",
};

const globals = globalThis as unknown as Record<string, unknown>;

function frameShim(): void {
  globals.requestAnimationFrame ??= (callback: (time: number) => void) => {
    queueMicrotask(() => callback(0));
    return 0;
  };
  globals.cancelAnimationFrame ??= () => undefined;
}

function recordSends(): { sent: unknown[]; restore: () => void } {
  const previous = connection.send;
  const sent: unknown[] = [];
  connection.send = (command: unknown) => {
    sent.push(command);
    return true;
  };
  return {
    sent,
    restore: () => {
      connection.send = previous;
    },
  };
}

let previousState: typeof connection.state;

beforeEach(() => {
  frameShim();
  previousState = connection.state;
  connection.state = "open";
  goal.records = [];
  goal.next = null;
  goal.runFile = null;
  goal.runTitle = null;
  goal.runState = "idle";
  goal.manualRunActive = false;
  goal.activity = [];
  goal.question = null;
  goal.draft = "";
  goal.lifecycle = { stage: "goal", pass: 1, work: null, paused: false };
  goal.lifecycleSeen = false;
  goal.goalReady = true;
  goal.creationActive = false;
  goal.revisionActive = false;
  goalSkills.skillsPrepActive = false;
  goal.maxLanes = 4;
  goal.maxLanesError = null;
  goal.maxLanesRevision = 0;
  goalSkills.skills = [];
  goal.resetting = false;
  goal.resetStatus = null;
});

afterEach(() => {
  cleanup();
  connection.state = previousState;
});

function overviewView() {
  const props = { tab: OVERVIEW, openTab: () => undefined, closeTab: () => undefined };
  return render(GoalWorkspace, { props });
}

test("the lane control renders the saved maximum, saves a whole number, refuses invalid input, and re-renders the answer", async () => {
  const sends = recordSends();
  try {
    const view = overviewView();
    const input = view.getByTestId("max-lanes-input") as HTMLInputElement;

    expect(input.value).toBe("4");
    expect(view.getByTestId("max-lanes-saved").textContent).toContain("4");

    await fireEvent.input(input, { target: { value: "6" } });
    await fireEvent.click(view.getByTestId("max-lanes-save"));
    expect(sends.sent.at(-1)).toEqual({ type: "setGoalMaxLanes", maxLanes: 6 });

    // The accepted frame carries the saved number; the field and the saved
    // line move to it without a reload.
    goal.handleEvent({ type: "goalSettings", maxLanes: 6 });
    await waitFor(() => expect(input.value).toBe("6"));
    expect(view.getByTestId("max-lanes-saved").textContent).toContain("6");

    for (const invalid of ["0", "-1", "2.5", ""]) {
      const before = sends.sent.length;
      await fireEvent.input(input, { target: { value: invalid } });
      await fireEvent.click(view.getByTestId("max-lanes-save"));
      expect(sends.sent.length).toBe(before);
      const error = await waitFor(() => view.getByTestId("max-lanes-error"));
      expect(error.getAttribute("role")).toBe("alert");
      expect(error.textContent?.trim().length).toBeGreaterThan(0);
      expect(goal.maxLanes).toBe(6);
      expect(view.getByTestId("max-lanes-saved").textContent).toContain("6");
    }
  } finally {
    sends.restore();
  }
});

test("a server refusal shows its message and keeps the saved maximum", async () => {
  const sends = recordSends();
  try {
    const view = overviewView();
    const input = view.getByTestId("max-lanes-input") as HTMLInputElement;
    await fireEvent.input(input, { target: { value: "8" } });
    await fireEvent.click(view.getByTestId("max-lanes-save"));
    expect(sends.sent.at(-1)).toEqual({ type: "setGoalMaxLanes", maxLanes: 8 });

    connection.receiveFrame({
      type: "error",
      command: "setGoalMaxLanes",
      message: "The maximum implementation lanes must be a whole number of at least 1.",
    });
    goal.handleEvent({
      type: "error",
      command: "setGoalMaxLanes",
      message: "The maximum implementation lanes must be a whole number of at least 1.",
    });

    const error = await waitFor(() => view.getByTestId("max-lanes-error"));
    expect(error.textContent).toContain("whole number of at least 1");
    expect(goal.maxLanes).toBe(4);
    expect(view.getByTestId("max-lanes-saved").textContent).toContain("4");
  } finally {
    sends.restore();
  }
});

test("a goal read carrying the saved maximum seeds the control", async () => {
  const view = overviewView();
  const input = view.getByTestId("max-lanes-input") as HTMLInputElement;
  expect(input.value).toBe("4");

  goal.handleEvent({ type: "goal", text: "# The goal", maxLanes: 9 });
  await waitFor(() => expect(input.value).toBe("9"));
  expect(view.getByTestId("max-lanes-saved").textContent).toContain("9");
});
