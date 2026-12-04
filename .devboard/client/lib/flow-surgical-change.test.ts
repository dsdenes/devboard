import { afterEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the store and the
// connection it dispatches through load after registration.
const { FlowStore } = await import("./flow.svelte");
const { connection } = await import("./connection.svelte");

const originalSend = connection.send;

afterEach(() => {
  connection.send = originalSend;
});

/** One `flowSnapshot` frame with the field set the server answers. */
function snapshot(
  status: string,
  surgicalChange: unknown,
): { type: string } & Record<string, unknown> {
  return {
    type: "flowSnapshot",
    status,
    sessionId: "issue-2436",
    surgicalChange,
    goal: "The stored session",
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

test("the snapshot carries the session's value and a missing value reads as off", () => {
  const flow = new FlowStore();
  expect(flow.surgicalChange).toBe(false);

  flow.handleEvent(snapshot("stopped", true));
  expect(flow.surgicalChange).toBe(true);

  flow.handleEvent(snapshot("stopped", false));
  expect(flow.surgicalChange).toBe(false);

  flow.handleEvent(snapshot("stopped", true));
  flow.handleEvent(snapshot("stopped", undefined));
  expect(flow.surgicalChange).toBe(false);
});

test("only an idle session dispatches the setting and it never starts a run", () => {
  const flow = new FlowStore();
  const sent: unknown[] = [];
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;

  flow.handleEvent(snapshot("running", false));
  flow.setSurgicalChange(true);
  expect(sent).toEqual([]);

  flow.handleEvent(snapshot("restoring", false));
  flow.setSurgicalChange(true);
  expect(sent).toEqual([]);

  flow.handleEvent(snapshot("stopped", false));
  flow.setSurgicalChange(true);
  expect(sent).toEqual([{ type: "setFlowSurgicalChange", enabled: true }]);

  flow.setSurgicalChange(false);
  expect(sent).toEqual([
    { type: "setFlowSurgicalChange", enabled: true },
    { type: "setFlowSurgicalChange", enabled: false },
  ]);
});
