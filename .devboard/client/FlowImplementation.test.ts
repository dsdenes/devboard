import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist.
const { cleanup, render } = await import("@testing-library/svelte");
const { default: FlowImplementation } = await import("./FlowImplementation.svelte");
const { flow } = await import("./lib/flow.svelte");

beforeEach(() => {
  flow.sessionId = "flow-1";
  flow.status = "running";
  flow.surgicalChange = false;
  flow.goal = "";
  flow.goalCreation = null;
  flow.decisionBoard = "";
  flow.activity = [];
  flow.files = [];
  flow.decisions = [];
  flow.steering = [];
  flow.checkpoints = [];
  flow.blockers = [];
  flow.verification = null;
  flow.pr = null;
  flow.prError = null;
  flow.leftover = null;
  flow.question = null;
  flow.conversation = null;
  flow.steeringDraft = "";
});

afterEach(() => {
  cleanup();
});

function mount(): void {
  render(FlowImplementation);
}

test("the implementation page stacks the stream over the tracker and never shows the goal", () => {
  flow.goal = "SECRET GOAL TEXT that belongs to the goal page";
  flow.goalCreation = {
    activity: ["interview line"],
    question: { id: "gq", message: "Which scope?", options: [] },
  };
  flow.activity = ["first line", "second line\n  indented continuation", "third line"];

  mount();

  const stream = document.querySelector('[data-testid="flow-stream-scroll"]');
  const tracker = document.querySelector('[data-testid="flow-tracker-scroll"]');
  expect(stream).not.toBeNull();
  expect(tracker).not.toBeNull();
  expect(stream?.contains(tracker as Node)).toBe(false);
  expect(tracker?.contains(stream as Node)).toBe(false);
  expect(
    (stream as Node).compareDocumentPosition(tracker as Node) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  const streamText = stream?.textContent ?? "";
  expect(streamText).toContain("first line");
  expect(streamText).toContain("second line\n  indented continuation");
  expect(streamText).toContain("third line");
  expect(streamText.indexOf("first line")).toBeLessThan(streamText.indexOf("second line"));
  expect(streamText.indexOf("second line")).toBeLessThan(streamText.indexOf("third line"));

  const pageText = document.body.textContent ?? "";
  expect(pageText).not.toContain("SECRET GOAL TEXT");
  expect(document.querySelector('[data-testid="flow-goal-text"]')).toBeNull();
  expect(document.querySelector('[data-testid="elaborate-flow-goal"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-question"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-goal-active"]')).toBeNull();
});

test("the tracker keeps only steering and the pending question; files, commits, and the pull request moved to the menu", () => {
  flow.decisionBoard = "The decision board text.";
  flow.steering = [
    { id: "n1", timestamp: "2026-11-01T00:00:00.000Z", source: "developer", text: "Steer left", status: "new" },
  ];
  flow.decisions = [
    {
      id: "w1",
      category: "contract",
      concept: "One decision concept",
      summary: "One decision summary",
      files: ["src/a.ts"],
      accepted: false,
    },
  ];
  flow.question = { id: "q1", message: "Which path?", options: [] };
  flow.files = [
    { path: "src/a.ts", status: "modified", insertions: 2, deletions: 1, diff: "" },
  ];
  flow.checkpoints = [
    {
      id: "cp-1",
      timestamp: "2026-11-01T01:00:00.000Z",
      summary: "One checkpoint summary",
      files: [],
      commit: "abcdef123456",
      verification: "passed",
    },
  ];
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "live",
  };
  flow.blockers = [
    { id: "b1", timestamp: "2026-11-01T02:00:00.000Z", text: "An open blocker", dismissed: false },
    { id: "b2", timestamp: "2026-11-01T03:00:00.000Z", text: "A dismissed blocker", dismissed: true },
  ];

  mount();

  const stream = document.querySelector('[data-testid="flow-stream-pane"]');
  const tracker = document.querySelector('[data-testid="flow-tracker-scroll"]');
  const blockers = document.querySelector('[data-testid="flow-blockers"]');
  expect(tracker?.firstElementChild?.getAttribute("data-testid")).toBe("flow-steering");
  expect(tracker?.textContent ?? "").toContain("Which path?");
  expect(tracker?.textContent ?? "").not.toContain("The decision board text.");
  expect(tracker?.textContent ?? "").not.toContain("One decision concept");
  expect(tracker?.textContent ?? "").not.toContain("An open blocker");
  expect(blockers).not.toBeNull();
  expect(tracker?.contains(blockers as Node)).toBe(false);
  expect(
    (blockers as Node).compareDocumentPosition(stream as Node) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  const text = tracker?.textContent ?? "";
  expect(text).toContain("Steer left");
  expect(text).toContain("developer");
  expect(text).not.toContain("src/a.ts");
  expect(text).not.toContain("+2/-1");
  expect(text).not.toContain("One checkpoint summary");
  expect(text).not.toContain("passed");
  expect(text).not.toContain("#2348");
  expect(blockers?.textContent ?? "").toContain("An open blocker");
  expect(blockers?.textContent ?? "").not.toContain("A dismissed blocker");
  expect(document.querySelectorAll('[data-testid="flow-blocker"]').length).toBe(1);
});

test("the implementation page renders none of the three removed sections", () => {
  flow.status = "stopped";
  flow.files = [
    { path: "src/a.ts", status: "modified", insertions: 2, deletions: 1, diff: "" },
  ];
  flow.checkpoints = [
    {
      id: "cp-1",
      timestamp: "2026-11-01T01:00:00.000Z",
      summary: "One checkpoint summary",
      files: [],
      commit: "abcdef123456",
      verification: "passed",
    },
  ];
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "live",
  };

  mount();

  for (const testid of [
    "flow-files-section",
    "flow-checkpoints-section",
    "flow-pr-section",
    "flow-pr",
    "flow-pr-link",
    "retry-flow-pr",
    "mark-flow-pr-ready",
    "merge-flow-pr",
  ]) {
    expect(document.querySelector(`[data-testid="${testid}"]`)).toBeNull();
  }
  const pageText = document.body.textContent ?? "";
  for (const removed of ["Changed files", "Commits", "Pull request", "No changed files.", "No commits.", "No pull request yet."]) {
    expect(pageText).not.toContain(removed);
  }
});

test("the tracker shows its empty states without decision or blocker surfaces", () => {
  mount();

  const text = document.body.textContent ?? "";
  expect(text).toContain("No activity yet.");
  expect(text).toContain("No steering notes yet.");
  expect(text).not.toContain("No changed files.");
  expect(text).not.toContain("No commits.");
  expect(text).not.toContain("No pull request yet.");
  expect(text).not.toContain("No decisions");
  expect(text).not.toContain("No blockers.");
  expect(document.querySelector('[data-testid="flow-blockers"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-decisions-section"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-decisions-list"]')).toBeNull();
});

test("the header offers the session's surgical change setting and only an idle session may change it", () => {
  flow.status = "stopped";
  flow.surgicalChange = true;
  mount();

  const checkbox = document.querySelector(
    '[data-testid="flow-surgical-change"]',
  ) as HTMLInputElement | null;
  expect(checkbox).not.toBeNull();
  expect(checkbox?.checked).toBe(true);
  expect(checkbox?.disabled).toBe(false);
  expect(checkbox?.closest("label")?.textContent).toContain("surgical change");
  expect(document.querySelector('[data-testid="start-flow-implementation"]')).not.toBeNull();

  cleanup();
  flow.status = "running";
  mount();
  expect(
    (document.querySelector('[data-testid="flow-surgical-change"]') as HTMLInputElement).disabled,
  ).toBe(true);

  cleanup();
  flow.status = "restoring";
  mount();
  expect(
    (document.querySelector('[data-testid="flow-surgical-change"]') as HTMLInputElement).disabled,
  ).toBe(true);
});

test("verification is not on the implementation page", () => {
  flow.status = "stopped";
  flow.verification = {
    command: "bun test",
    status: "passed",
    timestamp: "2026-11-01T00:00:00.000Z",
    output: "0 failing tests",
  };

  mount();

  expect(document.querySelector('[data-testid="flow-verification"]')).toBeNull();
  expect(document.body.textContent ?? "").not.toContain("bun test");
});

test("a restoring session disables the editing controls and shows the restore notice", () => {
  flow.status = "restoring";
  flow.steeringDraft = "Still typed";

  mount();

  expect(document.querySelector('[data-testid="flow-decisions-state"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-decisions-restoring"]')).toBeNull();
  expect(
    (document.querySelector('[data-testid="flow-steering-text"]') as HTMLTextAreaElement).disabled,
  ).toBe(true);
  expect(
    (document.querySelector('[data-testid="send-flow-steering"]') as HTMLButtonElement).disabled,
  ).toBe(true);
  expect(
    (document.querySelector('[data-testid="start-flow-implementation"]') as HTMLButtonElement)
      .disabled,
  ).toBe(true);
});
