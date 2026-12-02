import { beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist; sessionStorage must be
// registered before the store module reads it.
const { FlowStore } = await import("./flow.svelte");

function stoppedSnapshot(sessionId: string): Record<string, unknown> {
  return {
    type: "flowSnapshot",
    status: "stopped",
    sessionId,
    goal: "# Flow goal",
    decisionBoard: "",
    worktree: null,
    branch: null,
    baseRevision: null,
    files: [],
    decisions: [],
    steering: [],
    checkpoints: [],
    verification: null,
    blockers: [],
    pr: null,
    prError: null,
    leftover: null,
    question: null,
    goalCreation: null,
    conversation: null,
    activity: [],
    notice: null,
    history: [],
  };
}

beforeEach(() => {
  sessionStorage.clear();
});

test("a reload replays a finished run's retained stream for the same session", () => {
  const before = new FlowStore();
  before.handleEvent({ type: "flowImplementationStarted", sessionId: "session-a" });
  before.handleEvent({ type: "flowActivity", text: "Reading the plan" });
  before.handleEvent({ type: "flowActivity", text: "second line\n  continued" });

  // The server's stopped snapshot carries no activity; the tab's retained
  // transcript is what a reload renders.
  const after = new FlowStore();
  after.handleEvent(stoppedSnapshot("session-a"));

  expect(after.activity).toEqual(["Reading the plan", "second line\n  continued"]);
});

test("another session never inherits the retained stream", () => {
  const before = new FlowStore();
  before.handleEvent({ type: "flowImplementationStarted", sessionId: "session-a" });
  before.handleEvent({ type: "flowActivity", text: "Session A work" });

  const other = new FlowStore();
  other.handleEvent(stoppedSnapshot("session-b"));

  expect(other.activity).toEqual([]);
});

test("starting a new implementation clears the retained stream", () => {
  const before = new FlowStore();
  before.handleEvent({ type: "flowImplementationStarted", sessionId: "session-a" });
  before.handleEvent({ type: "flowActivity", text: "First run" });

  before.handleEvent({ type: "flowImplementationStarted", sessionId: "session-a" });

  const after = new FlowStore();
  after.handleEvent(stoppedSnapshot("session-a"));

  expect(after.activity).toEqual([]);
});
