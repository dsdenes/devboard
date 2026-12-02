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
  render(FlowImplementation, {
    props: { openDecision: () => {}, openFile: () => {}, openCheckpoint: () => {} },
  });
}

test("the implementation page is a stream beside the tracker and never shows the goal", () => {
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

test("the tracker renders the board, steering, decisions, files, checkpoints, and blockers inline", () => {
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
      rationale: "Why it exists",
      files: ["src/a.ts"],
      accepted: false,
    },
  ];
  flow.files = [
    { path: "src/a.ts", status: "modified", insertions: 2, deletions: 1, diff: "" },
  ];
  flow.checkpoints = [
    {
      id: "cp-1",
      timestamp: "2026-11-01T01:00:00.000Z",
      summary: "One checkpoint summary",
      files: 1,
      commit: "abcdef123456",
      verification: "passed",
    },
  ];
  flow.blockers = [
    { id: "b1", timestamp: "2026-11-01T02:00:00.000Z", text: "An open blocker", dismissed: false },
    { id: "b2", timestamp: "2026-11-01T03:00:00.000Z", text: "A dismissed blocker", dismissed: true },
  ];

  mount();

  const tracker = document.querySelector('[data-testid="flow-tracker-scroll"]');
  const text = tracker?.textContent ?? "";
  expect(text).toContain("The decision board text.");
  expect(text).toContain("Steer left");
  expect(text).toContain("developer");
  expect(text).toContain("One decision concept");
  expect(text).toContain("One decision summary");
  expect(text).toContain("1 files");
  expect(text).toContain("src/a.ts");
  expect(text).toContain("+2/-1");
  expect(text).toContain("One checkpoint summary");
  expect(text).toContain("passed");
  expect(text).toContain("An open blocker");
  expect(text).toContain("A dismissed blocker");
  expect(text).toContain("Dismissed");
  expect(document.querySelectorAll('[data-testid="flow-blocker"]').length).toBe(2);
});

test("every inline tracker section shows its empty state", () => {
  mount();

  const text = document.body.textContent ?? "";
  expect(text).toContain("No activity yet.");
  expect(text).toContain("No decisions yet");
  expect(text).toContain("No steering notes yet.");
  expect(text).toContain("No decisions yet.");
  expect(text).toContain("No changed files.");
  expect(text).toContain("No commits.");
  expect(text).toContain("No blockers.");
  expect(text).toContain("No pull request yet.");
});

test("the pull request and verification keep their inline surface", () => {
  flow.status = "stopped";
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "live",
  };
  flow.verification = {
    command: "bun test",
    status: "passed",
    timestamp: "2026-11-01T00:00:00.000Z",
    output: "0 failing tests",
  };

  mount();

  const pr = document.querySelector('[data-testid="flow-pr"]');
  expect(pr?.textContent).toContain("github");
  expect(pr?.textContent).toContain("#2348");
  expect(pr?.textContent).toContain("live");
  expect(
    (document.querySelector('[data-testid="flow-pr-link"]') as HTMLAnchorElement).href,
  ).toBe("https://github.com/dsdenes/devboard/pull/2348");
  expect(document.querySelector('[data-testid="retry-flow-pr"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="mark-flow-pr-ready"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="merge-flow-pr"]')).not.toBeNull();
  const verification = document.querySelector('[data-testid="flow-verification"]');
  expect(verification?.textContent).toContain("bun test");
  expect(verification?.textContent).toContain("passed");
  expect(verification?.textContent).toContain("0 failing tests");
});

test("a restoring session disables the editing controls and shows the restore notice", () => {
  flow.status = "restoring";
  flow.steeringDraft = "Still typed";

  mount();

  expect(document.querySelector('[data-testid="flow-decisions-state"]')?.textContent?.trim()).toBe(
    "Restoring",
  );
  expect(document.querySelector('[data-testid="flow-decisions-restoring"]')).not.toBeNull();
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
