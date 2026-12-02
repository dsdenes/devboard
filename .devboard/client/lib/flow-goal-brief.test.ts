import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the store loads
// after registration.
const { FlowStore } = await import("./flow.svelte");
const { connection } = await import("./connection.svelte");

const originalSend = connection.send;

let flow: InstanceType<typeof FlowStore>;
let sent: Array<Record<string, unknown>> = [];

beforeEach(() => {
  sent = [];
  connection.send = ((command: Record<string, unknown>) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  flow = new FlowStore();
});

afterEach(() => {
  connection.send = originalSend;
});

test("a typed initial goal and request travels with the create command", () => {
  flow.goalBrief = "  Ship the flow brief field.  ";
  flow.createGoal();
  expect(sent).toEqual([{ type: "createFlowGoal", text: "Ship the flow brief field." }]);
});

test("an empty brief starts the interview without one", () => {
  flow.goalBrief = "   ";
  flow.createGoal();
  expect(sent).toEqual([{ type: "createFlowGoal" }]);
});

test("the brief clears only once the server confirms the interview began", () => {
  flow.goalBrief = "Ship the flow brief field.";
  flow.createGoal();
  expect(flow.goalBrief).toBe("Ship the flow brief field.");
  flow.handleEvent({ type: "flowGoalStarted" });
  expect(flow.goalBrief).toBe("");
});
