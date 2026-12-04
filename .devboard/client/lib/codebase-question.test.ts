import { describe, expect, test } from "bun:test";
import type { ConnectionStore } from "./connection.svelte";
import { CodebaseStore } from "./codebase.svelte";

/** Records every command so a test can assert what reached the socket. */
class RecordingSocket {
  sent: Record<string, unknown>[] = [];

  constructor(private readonly accepts = true) {}

  send(command: unknown): boolean {
    this.sent.push(command as Record<string, unknown>);
    return this.accepts;
  }
}

function connect(accepts = true): { codebase: CodebaseStore; socket: RecordingSocket } {
  const socket = new RecordingSocket(accepts);
  const codebase = new CodebaseStore(socket as unknown as ConnectionStore);
  return { codebase, socket };
}

/** Starts a sheet run, then delivers its one pending question. */
function asking(accepts = true): { codebase: CodebaseStore; socket: RecordingSocket } {
  const { codebase, socket } = connect(accepts);
  codebase.handleEvent({ type: "codebaseStarted", agent: "sheet" });
  codebase.handleEvent({
    type: "codebaseQuestion",
    id: 1,
    message: "Which name applies?",
    agent: "sheet",
    options: [
      { label: "Alpha", recommended: true },
      { label: "Beta", recommended: false },
    ],
  });
  return { codebase, socket };
}

describe("codebase pending questions", () => {
  test("an accepted answer sends one answer and keeps the panel until a snapshot confirms it", () => {
    const { codebase, socket } = asking();
    codebase.answerDraft = "Aurora";

    expect(codebase.answer("Alpha")).toBe(true);

    expect(codebase.question?.id).toBe(1);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(1);
    expect(codebase.answerDraft).toBe("Aurora");
    expect(socket.sent).toEqual([{ type: "answerCodebase", id: 1, value: "Alpha" }]);

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", questionId: null },
    });

    expect(codebase.question).toBeNull();
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
    expect(codebase.answerDraft).toBe("");
    expect(socket.sent).toHaveLength(1);
  });

  test("a dispatch the socket refused keeps the panel, the entry, and the typed draft", () => {
    const { codebase } = asking(false);
    codebase.answerDraft = "Aurora";

    expect(codebase.answer("Alpha")).toBe(false);

    expect(codebase.question?.id).toBe(1);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(1);
    expect(codebase.answerDraft).toBe("Aurora");
  });

  test("a blank answer keeps the question pending and sends nothing", () => {
    const { codebase, socket } = asking();

    codebase.answer("   ");

    expect(codebase.question?.id).toBe(1);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(1);
    expect(socket.sent).toEqual([]);
  });

  test("stopping clears every agent's pending question", () => {
    const { codebase } = asking();
    codebase.handleEvent({
      type: "codebaseQuestion",
      id: 2,
      message: "Which conventions?",
      agent: "conventions",
      options: [{ label: "Alpha", recommended: false }],
    });
    expect(codebase.agentQuestionOf("conventions")?.id).toBe(2);

    codebase.handleEvent({ type: "codebaseStopped" });

    expect(codebase.question).toBeNull();
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
    expect(codebase.agentQuestionOf("conventions")).toBeNull();
    expect(Object.values(codebase.agentQuestions).every((entry) => entry === null)).toBe(true);
  });

  test("an inactive snapshot drops a question left over from the previous run", () => {
    const { codebase } = asking();

    codebase.handleEvent({ type: "codebaseState", state: { active: false } });

    expect(codebase.active).toBe(false);
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
  });

  test("an active snapshot naming no question drops the panel and refuses an answer", () => {
    const { codebase, socket } = asking();
    codebase.answerDraft = "Aurora";

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet" },
    });

    expect(codebase.active).toBe(true);
    expect(codebase.question).toBeNull();
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
    expect(codebase.answerDraft).toBe("");

    codebase.answer("Alpha");

    expect(socket.sent).toEqual([]);
  });

  test("an active snapshot naming the pending question keeps the panel and its draft", () => {
    const { codebase } = asking();
    codebase.answerDraft = "Aurora";

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", questionId: 1 },
    });

    expect(codebase.question?.id).toBe(1);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(1);
    expect(codebase.answerDraft).toBe("Aurora");
  });

  test("an active snapshot naming another question discards the panel and its draft", () => {
    const { codebase } = asking();
    codebase.answerDraft = "Aurora";

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", questionId: 2 },
    });

    expect(codebase.question).toBeNull();
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
    expect(codebase.answerDraft).toBe("");

    codebase.handleEvent({
      type: "codebaseQuestion",
      id: 2,
      message: "Which conventions apply?",
      agent: "sheet",
      options: [{ label: "Alpha", recommended: false }],
    });

    expect(codebase.question?.id).toBe(2);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(2);
    expect(codebase.answerDraft).toBe("");
  });
});

describe("replayed codebase frames", () => {
  const question = {
    type: "codebaseQuestion",
    id: 1,
    message: "Which name applies?",
    agent: "sheet",
    options: [{ label: "Alpha", recommended: true }],
  };

  /** A page that read the workspace once, with a run and its question live. */
  function polling(): CodebaseStore {
    const { codebase } = connect();
    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", runId: "run-1" },
    });
    codebase.handleEvent({ type: "codebaseStarted", runId: "run-1", agent: "sheet" });
    codebase.handleEvent({ type: "codebaseActivity", agent: "sheet", text: "Reading the sheet." });
    codebase.handleEvent(question);
    codebase.answerDraft = "Aurora";
    return codebase;
  }

  test("a poll repeating the run and its question keeps the typed answer", () => {
    const codebase = polling();

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", runId: "run-1", questionId: 1 },
    });
    codebase.handleEvent({ type: "codebaseStarted", runId: "run-1", agent: "sheet" });
    codebase.handleEvent({ type: "codebaseActivity", agent: "sheet", text: "Reading the sheet." });
    codebase.handleEvent(question);

    expect(codebase.active).toBe(true);
    expect(codebase.activeAgent).toBe("sheet");
    expect(codebase.question?.id).toBe(1);
    expect(codebase.agentQuestionOf("sheet")?.id).toBe(1);
    expect(codebase.answerDraft).toBe("Aurora");
    expect(codebase.activity).toEqual(["Reading the sheet."]);
  });

  test("a different run clears the typed answer and its question", () => {
    const codebase = polling();

    codebase.handleEvent({ type: "codebaseStarted", runId: "run-2", agent: "sheet" });

    expect(codebase.runId).toBe("run-2");
    expect(codebase.question).toBeNull();
    expect(codebase.agentQuestionOf("sheet")).toBeNull();
    expect(codebase.answerDraft).toBe("");
  });

  test("a different question on the same run clears the typed answer", () => {
    const codebase = polling();

    codebase.handleEvent({ ...question, id: 2, message: "Which conventions apply?" });

    expect(codebase.question?.id).toBe(2);
    expect(codebase.answerDraft).toBe("");
  });

  test("a fresh page keeps the run, its activity, and its pending question", () => {
    const { codebase } = connect();

    codebase.handleEvent({
      type: "codebaseState",
      state: { active: true, activeAgent: "sheet", runId: "run-1" },
    });
    codebase.handleEvent({ type: "codebaseStarted", runId: "run-1", agent: "sheet" });
    codebase.handleEvent({ type: "codebaseActivity", agent: "sheet", text: "Reading the sheet." });
    codebase.handleEvent(question);

    expect(codebase.active).toBe(true);
    expect(codebase.activity).toEqual(["Reading the sheet."]);
    expect(codebase.question?.id).toBe(1);
    expect(codebase.answerDraft).toBe("");
  });
});
