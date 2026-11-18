import { afterEach, expect, jest, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import type { IssuesAgent, RunQuestion } from "./types";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the store, the latch
// it feeds, and the connection it dispatches through load after registration.
const { IssuesStore } = await import("./issues.svelte");
const { connection } = await import("./connection.svelte");
const { COMMAND_CEILING_MS, createCommandBusy } = await import("./command-busy.svelte");

const originalSend = connection.send;

afterEach(() => {
  connection.send = originalSend;
  jest.useRealTimers();
});

const QUESTION_A: RunQuestion = {
  id: 7,
  message: "Which file should change first?",
  options: [],
};

const QUESTION_B: RunQuestion = {
  id: 8,
  message: "Which suite proves the change?",
  options: [],
};

/** The question run B asks after its first one was answered. */
const QUESTION_B2: RunQuestion = {
  id: 9,
  message: "Which command proves it?",
  options: [],
};

/** One live agent that asks `question`, or waits when it asked none. */
function agent(runId: string, question: RunQuestion | null): IssuesAgent {
  return {
    runId,
    issueNumber: runId === "run-a" ? 1 : 2,
    startedAt: "2026-01-01T00:00:00.000Z",
    question,
    acp: null,
  };
}

/** One `issuesState` snapshot naming the live agents and nothing else. */
function snapshot(agents: IssuesAgent[]): Record<string, unknown> {
  return {
    type: "issuesState",
    present: true,
    repo: "owner/repo",
    root: "/checkout",
    lifecycle: "running",
    enabled: true,
    paused: false,
    attached: true,
    worker: null,
    poll: null,
    queue: [],
    runs: [],
    agents,
    cooldowns: {},
    lastError: null,
    lastExitCode: null,
    finishedAt: null,
    notice: null,
    updatedAt: null,
  };
}

/** The latch `IssuesQuestion` builds for one run's Answer control. */
function answerLatch(store: InstanceType<typeof IssuesStore>, runId: string) {
  return createCommandBusy({ label: "Answer", evidence: () => store.answerRevision(runId) });
}

/** A store holding two live agents, each asking its own question. */
function twoQuestions(): InstanceType<typeof IssuesStore> {
  const store = new IssuesStore();
  store.handleEvent(snapshot([agent("run-a", QUESTION_A), agent("run-b", QUESTION_B)]));
  connection.send = (() => true) as typeof connection.send;
  return store;
}

test("a snapshot settles only the answer whose own question it withdrew", () => {
  jest.useFakeTimers();
  const store = twoQuestions();
  const latchA = answerLatch(store, "run-a");
  const latchB = answerLatch(store, "run-b");
  latchA.start();
  latchB.start();
  expect(store.submitAgentAnswer("run-a", QUESTION_A.id, "the queue first")).toBe(true);
  expect(store.submitAgentAnswer("run-b", QUESTION_B.id, "the client suite")).toBe(true);

  // The snapshot changes only run B's projection: run A still asks the
  // question its answer answered, so its control is never released by it.
  store.handleEvent(snapshot([agent("run-a", QUESTION_A), agent("run-b", QUESTION_B2)]));
  expect(store.answerRevision("run-a")).toBe(0);
  latchA.settle();
  expect(latchA.busy).toBe(true);
  expect(store.answerRevision("run-b")).toBe(1);
  latchB.settle();
  expect(latchB.busy).toBe(false);

  // The snapshot that withdraws run A's question answers it exactly once.
  store.handleEvent(snapshot([agent("run-a", null), agent("run-b", QUESTION_B2)]));
  expect(store.answerRevision("run-a")).toBe(1);
  latchA.settle();
  expect(latchA.busy).toBe(false);

  jest.advanceTimersByTime(COMMAND_CEILING_MS);
  expect(latchA.notice).toBeNull();
});

test("an unrelated command's refusal releases no answer control", () => {
  jest.useFakeTimers();
  const store = twoQuestions();
  const latchA = answerLatch(store, "run-a");
  latchA.start();
  expect(store.submitAgentAnswer("run-a", QUESTION_A.id, "the queue first")).toBe(true);

  store.handleEvent({
    type: "error",
    message: "Closing an issue needs its number.",
    command: "closeIssue",
  });
  expect(store.answerRevision("run-a")).toBe(0);
  expect(store.answerRevision("run-b")).toBe(0);
  latchA.settle();
  expect(latchA.busy).toBe(true);

  // The refusal of the dispatched answer itself is still that answer.
  store.handleEvent({
    type: "error",
    message: "That question is no longer waiting for an answer.",
    command: "answerIssues",
  });
  expect(store.answerRevision("run-a")).toBe(1);
  latchA.settle();
  expect(latchA.busy).toBe(false);
});

test("a refusal that names no command still answers the dispatched answer", () => {
  const store = twoQuestions();
  expect(store.submitAgentAnswer("run-b", QUESTION_B.id, "the client suite")).toBe(true);

  store.handleEvent({
    type: "error",
    message: "That question is no longer waiting for an answer.",
  });

  expect(store.answerRevision("run-b")).toBe(1);
  expect(store.answerRevision("run-a")).toBe(0);
});

test("two controls answering one run's question are both accounted for", () => {
  const store = twoQuestions();
  expect(store.submitAgentAnswer("run-a", QUESTION_A.id, "the queue first")).toBe(true);
  expect(store.submitAgentAnswer("run-a", QUESTION_A.id, "the queue first")).toBe(true);

  store.handleEvent(snapshot([agent("run-a", null), agent("run-b", QUESTION_B)]));

  expect(store.answerRevision("run-a")).toBe(2);
});
