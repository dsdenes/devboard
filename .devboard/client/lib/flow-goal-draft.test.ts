import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the store loads
// after registration.
const { FlowStore } = await import("./flow.svelte");

interface DraftSnapshot {
  sessionId: string;
  question: { id: string; message: string; options: never[] } | null;
  activity: string[];
}

/** One `flowSnapshot` carrying a goal interview, as the server answers it. */
function snapshot({ sessionId, question, activity }: DraftSnapshot): Record<string, unknown> {
  return {
    type: "flowSnapshot",
    sessionId,
    status: "idle",
    goal: "",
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
    goalCreation: { activity, question, error: null },
    conversation: null,
    activity: [],
    notice: null,
    history: [],
  };
}

const QUESTION = { id: "question-1", message: "Choose an answer", options: [] as never[] };

beforeEach(() => localStorage.clear());
afterEach(() => localStorage.clear());

test("a reload restores the typed goal answer for its own session and question", () => {
  const first = new FlowStore();
  first.handleEvent(
    snapshot({
      sessionId: "session-1",
      question: QUESTION,
      activity: ["Interviewing the developer about the Flow goal"],
    }),
  );
  first.setAnswer("goal", "keep this answer");

  // A reload constructs the store again and receives the same snapshot.
  const reloaded = new FlowStore();
  reloaded.handleEvent(
    snapshot({
      sessionId: "session-1",
      question: QUESTION,
      activity: ["Interviewing the developer about the Flow goal"],
    }),
  );

  expect(reloaded.sessionId).toBe("session-1");
  expect(reloaded.goalCreation?.question?.id).toBe("question-1");
  expect(reloaded.goalCreation?.activity).toEqual([
    "Interviewing the developer about the Flow goal",
  ]);
  expect(reloaded.answers.goal).toBe("keep this answer");
});

test("a different question starts empty and drops the old draft", () => {
  const first = new FlowStore();
  first.handleEvent(snapshot({ sessionId: "session-1", question: QUESTION, activity: [] }));
  first.setAnswer("goal", "keep this answer");

  const other = new FlowStore();
  other.handleEvent(
    snapshot({
      sessionId: "session-1",
      question: { id: "question-2", message: "And the boundary?", options: [] },
      activity: [],
    }),
  );

  expect(other.answers.goal).toBe("");
});

test("a different session starts empty even with the same question id", () => {
  const first = new FlowStore();
  first.handleEvent(snapshot({ sessionId: "session-1", question: QUESTION, activity: [] }));
  first.setAnswer("goal", "keep this answer");

  const other = new FlowStore();
  other.handleEvent(snapshot({ sessionId: "session-2", question: QUESTION, activity: [] }));

  expect(other.answers.goal).toBe("");
});

test("a confirmed answer removes the stored draft", () => {
  const flow = new FlowStore();
  flow.handleEvent(snapshot({ sessionId: "session-1", question: QUESTION, activity: [] }));
  flow.setAnswer("goal", "keep this answer");
  flow.handleEvent({ type: "flowGoalStopped", completed: true, text: "# Flow goal" });

  const reloaded = new FlowStore();
  reloaded.handleEvent(snapshot({ sessionId: "session-1", question: QUESTION, activity: [] }));

  expect(reloaded.answers.goal).toBe("");
});
