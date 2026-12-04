import { afterEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

/** The shipped stylesheet, read the way `theme-tokens.test.ts` mounts it. */
const CSS = readFileSync(new URL("./app.css", import.meta.url), "utf8");

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// The renderer measures its gutter width on a canvas. happy-dom has no 2d
// context, so the test supplies the one call the renderer makes.
const originalGetContext = HTMLCanvasElement.prototype.getContext;
HTMLCanvasElement.prototype.getContext = function (contextId: string) {
  if (contextId === "2d") {
    return {
      font: "",
      measureText: (text: string) => ({ width: text.length * 7 }),
    } as unknown as CanvasRenderingContext2D;
  }
  return null;
} as typeof HTMLCanvasElement.prototype.getContext;

// These imports evaluate after the DOM globals exist, which the component and
// the testing library both need.
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: FlowMode } = await import("./FlowMode.svelte");
const { flow } = await import("./lib/flow.svelte");
const { layout } = await import("./lib/layout.svelte");

const TEXT_PATH = "src/app.ts";
const OMITTED_PATH = "assets/logo.png";

const TEXT_DIFF = `diff --git a/src/app.ts b/src/app.ts
index 1111111..2222222 100644
--- a/src/app.ts
+++ b/src/app.ts
@@ -1,4 +1,5 @@
 const greeting = "hello";
-const count = 1;
+const count = 2;
+const enabled = true;
 console.log(greeting, count, enabled);
`;

function seedFlow(): void {
  flow.applySnapshot({
    sessionId: "session-1",
    status: "idle",
    surgicalChange: false,
    goal: "Ship the diff view",
    decisionBoard: "",
    worktree: "/worktree",
    branch: "flow/diff",
    baseRevision: "abc123",
    files: [
      {
        path: TEXT_PATH,
        status: "modified",
        insertions: 2,
        deletions: 1,
        diff: TEXT_DIFF,
      },
      {
        path: OMITTED_PATH,
        status: "added",
        insertions: 0,
        deletions: 0,
        diff: "",
        omitted: "binary",
      },
    ],
    decisions: [
      {
        id: "decision-1",
        category: "structure",
        concept: "Move the diff rendering",
        summary: "The diff view changes renderer",
        files: [TEXT_PATH, OMITTED_PATH],
        accepted: false,
      },
    ],
    steering: [],
    checkpoints: [
      {
        id: "checkpoint-abc1234",
        timestamp: "2026-01-01T00:00:00.000Z",
        summary: "feat: the recorded unit",
        files: [
          {
            path: TEXT_PATH,
            status: "modified",
            insertions: 2,
            deletions: 1,
            diff: TEXT_DIFF,
          },
          {
            path: OMITTED_PATH,
            status: "added",
            insertions: 0,
            deletions: 0,
            diff: "",
            omitted: "binary",
          },
        ],
        commit: "abc1234",
        verification: "passed",
        command: "cargo test --workspace",
        output: "test result: ok. 12 passed; 0 failed\n",
      },
    ],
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
  });
}

function openTab(kind: string, resourceId: string, title: string, onOpenTab?: (tab: unknown) => void) {
  return render(FlowMode, {
    props: {
      tab: { id: `${kind}:${resourceId}`, kind, resourceId, title },
      openTab: onOpenTab ?? (() => {}),
      closeTab: () => {},
    },
  });
}

function openFileTab(path: string) {
  return openTab("file", path, "File diff");
}

afterEach(() => {
  cleanup();
});

test("a file tab shows one header, a GitHub-style unified diff, and a layout toggle", async () => {
  seedFlow();
  layout.theme = "dark";
  const view = openFileTab(TEXT_PATH);
  await tick();

  const scope = view.getByTestId("flow-view");
  const pathCount = scope.textContent?.split(TEXT_PATH).length ?? 1;
  expect(pathCount - 1).toBe(1);

  // The removed right-side details pane and its labels are gone.
  expect(view.queryByText("File")).toBeNull();
  expect(view.queryByText("Path")).toBeNull();
  expect(view.queryByText("Status")).toBeNull();
  expect(view.queryByText("Insertions")).toBeNull();
  expect(view.queryByText("Deletions")).toBeNull();
  expect(view.container.querySelector("dl")).toBeNull();
  expect(view.container.querySelector(".split-fill")).toBeNull();

  // The header carries the status and the line counts.
  const header = view.getByTestId("flow-diff-header");
  expect(header.textContent).toContain("modified");
  expect(header.textContent).toContain("+2/-1");

  // The diff opens unified, keeps both gutters, and is syntax-highlighted.
  const diff = view.getByTestId("flow-diff");
  expect(diff.getAttribute("data-layout")).toBe("unified");
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  expect(view.container.querySelector(".split-diff-view")).toBeNull();
  expect(view.container.querySelector("[data-line-old-num]")).not.toBeNull();
  expect(view.container.querySelector("[data-line-new-num]")).not.toBeNull();
  const firstHunk = view.getByTestId("flow-diff-hunk");
  expect(firstHunk.textContent).toContain("@@ -1,4 +1,5 @@");
  expect(view.container.querySelector('[data-operator="+"]')).not.toBeNull();
  expect(view.container.querySelector('[data-operator="-"]')).not.toBeNull();
  expect(
    view.container.querySelector(".diff-line-syntax-raw [class*='hljs-']"),
  ).not.toBeNull();
  expect(view.container.querySelector("pre")).toBeNull();

  // The toggle swaps layouts in place and back.
  const toggle = view.getByTestId("flow-diff-layout");
  await fireEvent.click(toggle);
  await tick();
  expect(diff.getAttribute("data-layout")).toBe("split");
  expect(view.container.querySelector(".split-diff-view")).not.toBeNull();
  expect(view.container.querySelector(".unified-diff-view")).toBeNull();

  await fireEvent.click(toggle);
  await tick();
  expect(diff.getAttribute("data-layout")).toBe("unified");
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  expect(view.container.querySelector(".split-diff-view")).toBeNull();
});

test("a commit tab stacks every changed file with one layout control", async () => {
  seedFlow();
  layout.theme = "dark";
  const view = openTab("checkpoint", "checkpoint-abc1234", "abc1234 feat: the recorded unit");
  await tick();

  const changes = view.getByTestId("flow-commit-changes");
  expect(changes.textContent).toContain("Changed files");
  expect(view.getByTestId("flow-commit-changes-count").textContent).toContain("2 files");

  const files = view.getAllByTestId("flow-diff-file");
  expect(files).toHaveLength(2);
  expect(files[0]!.getAttribute("data-path")).toBe(TEXT_PATH);
  expect(files[0]!.textContent).toContain("modified");
  expect(files[0]!.textContent).toContain("+2/-1");
  expect(files[0]!.textContent).toContain("@@ -1,4 +1,5 @@");
  expect(files[1]!.getAttribute("data-path")).toBe(OMITTED_PATH);
  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");

  // One switch governs the whole stack, not one per file header.
  expect(view.getAllByTestId("flow-diff-layout")).toHaveLength(1);
  const diff = view.getByTestId("flow-diff");
  expect(diff.getAttribute("data-layout")).toBe("unified");
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();

  await fireEvent.click(view.getByTestId("flow-diff-layout"));
  await tick();
  expect(diff.getAttribute("data-layout")).toBe("split");
  expect(view.container.querySelector(".split-diff-view")).not.toBeNull();
  expect(view.container.querySelector(".unified-diff-view")).toBeNull();
});

test("a commit with no changed files states that instead of rendering a diff", async () => {
  seedFlow();
  flow.checkpoints = [
    {
      id: "checkpoint-empty",
      timestamp: "2026-01-01T00:00:00.000Z",
      summary: "chore: merge",
      files: [],
      commit: "def5678",
      verification: "not-run",
    },
  ];
  const view = openTab("checkpoint", "checkpoint-empty", "def5678 chore: merge");
  await tick();

  expect(view.getByTestId("flow-commit-changes-count").textContent).toContain("0 files");
  expect(view.getByTestId("flow-commit-changes-empty").textContent).toContain(
    "No changed files were recorded for this commit.",
  );
  expect(view.queryByTestId("flow-diff")).toBeNull();
});

test("closing the file diff returns to the Overview page", async () => {
  seedFlow();
  const opened: unknown[] = [];
  const closed: unknown[] = [];
  render(FlowMode, {
    props: {
      tab: { id: `file:${TEXT_PATH}`, kind: "file", resourceId: TEXT_PATH, title: "File diff" },
      openTab: (tab: unknown) => opened.push(tab),
      closeTab: (tab: unknown) => closed.push(tab),
    },
  });
  await tick();

  await fireEvent.click(document.querySelector('[data-testid="close-flow-diff"]') as Element);
  expect(closed).toHaveLength(1);
  expect(opened).toEqual([
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
  ]);
});

test("the decision board page shows the board and its decision list", async () => {
  seedFlow();
  flow.decisionBoard = "Sessions are stored on disk.";
  const view = openTab("decision-board", "decision-board", "Decision board");
  await tick();

  expect(view.getByTestId("flow-decisions").textContent).toContain("Sessions are stored on disk.");
  expect(view.getAllByTestId("flow-decision")).toHaveLength(1);
  expect(view.container.textContent).toContain("Move the diff rendering");
  // The row carries the concept and the one description, never a file counter.
  expect(view.container.textContent).toContain("The diff view changes renderer");
  expect(view.container.textContent).not.toContain("2 files");
  expect(view.queryByText("Change decisions")).toBeNull();
});

test("an omitted file keeps its message and renders no diff body", async () => {
  seedFlow();
  const view = openFileTab(OMITTED_PATH);
  await tick();

  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");
  expect(view.container.querySelector(".diff-tailwindcss-wrapper")).toBeNull();
  expect(view.queryByTestId("flow-diff-layout")).toBeNull();
});

test("a decision detail stacks its description above one full-width diff and swaps it in place", async () => {
  seedFlow();
  const opened: unknown[] = [];
  const view = openTab("decision", "decision-1", "Move the diff rendering", (tab) =>
    opened.push(tab),
  );
  await tick();

  // The concept is the sidebar's title; the detail repeats neither it nor a
  // close control, and the stacked diff has no label of its own.
  expect(view.queryByText("Move the diff rendering")).toBeNull();
  expect(view.queryByTestId("close-flow-decision-detail")).toBeNull();
  expect(view.queryByTestId("close-flow-diff")).toBeNull();
  expect(view.queryByText("Diff")).toBeNull();

  // The description and the diff share one full-width column: no split pane
  // and no drag handle narrow either surface.
  expect(view.container.querySelector(".split-fill")).toBeNull();
  expect(view.queryByTestId("pane-handle")).toBeNull();
  const layoutColumn = view.getByTestId("flow-decision-layout");
  const detail = view.getByTestId("flow-decision-detail");
  const diffPanel = view.getByTestId("flow-decision-diff");
  expect(layoutColumn.contains(detail)).toBe(true);
  expect(layoutColumn.contains(diffPanel)).toBe(true);
  expect(detail.nextElementSibling).toBe(diffPanel);

  expect(view.container.textContent).toContain("The diff view changes renderer");
  // One description, no Details section, and the file rows carry no label.
  expect(view.container.textContent).not.toContain("Details");
  expect(view.container.textContent).not.toContain("Files");

  // The category pill carries the attribute the shared `.badge[data-category]`
  // color code selects, and its class keeps the column from stretching it.
  const category = view.getByTestId("flow-decision-category");
  expect(category.textContent?.trim()).toBe("structure");
  expect(category.getAttribute("data-category")).toBe("structure");
  expect(category.classList.contains("flow-decision__category")).toBe(true);
  expect(CSS).toMatch(/\.flow-decision__category\s*\{[^}]*align-self:\s*flex-start\s*;/);

  const files = view.getAllByTestId("flow-decision-file");
  expect(files).toHaveLength(2);
  expect(files[0]?.getAttribute("aria-current")).toBe("true");

  // The first file is selected, so one diff is shown and the toggle works.
  expect(view.getAllByTestId("flow-diff-header")).toHaveLength(1);
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  await fireEvent.click(view.getAllByTestId("flow-diff-layout")[0]!);
  await tick();
  expect(view.container.querySelector(".split-diff-view")).not.toBeNull();

  // Selecting the omitted file swaps the full-width diff in place and
  // navigates nowhere.
  await fireEvent.click(files[1]!);
  await tick();
  expect(opened).toHaveLength(0);
  expect(view.getAllByTestId("flow-diff-header")).toHaveLength(1);
  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");
  expect(files[1]?.getAttribute("aria-current")).toBe("true");
  expect(view.getByTestId("flow-decision-layout").contains(diffPanel)).toBe(true);
});

// Keep the patch scoped to this file's lifetime.
afterEach(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
});

test("a decision's conversation renders inline below its button row, with no tab", async () => {
  seedFlow();
  flow.conversation = {
    decisionId: "decision-1",
    messages: [
      { role: "developer", text: "Why this renderer?" },
      { role: "agent", text: "One pane per file." },
    ],
    activity: ["Reading the diff renderer"],
    question: { id: 7, message: "Keep the hunk header?", options: [] },
  };
  const opened: unknown[] = [];
  const view = openTab("decision", "decision-1", "Move the diff rendering", (tab) =>
    opened.push(tab),
  );
  await tick();

  // The page is the decision detail, and the conversation opened no tab.
  expect(opened).toHaveLength(0);
  expect(view.getByTestId("flow-decision-detail")).not.toBeNull();

  // The panel sits directly below the Accept / Discuss / Refuse row.
  const panel = view.getByTestId("flow-conversation");
  const row = view.getByTestId("flow-decision-discuss").parentElement;
  expect(row?.nextElementSibling).toBe(panel);

  // Every conversation control the separate tab carried is here.
  expect(view.getByTestId("flow-conversation-messages").textContent).toContain(
    "Why this renderer?",
  );
  expect(view.getByTestId("flow-conversation-question")).not.toBeNull();
  expect(view.getByTestId("flow-conversation-input")).not.toBeNull();
  expect(view.getByTestId("send-flow-conversation")).not.toBeNull();
  expect(view.getByTestId("flow-conclusion")).not.toBeNull();
  expect(view.getByTestId("send-flow-conclusion")).not.toBeNull();
  expect(view.getByTestId("close-flow-conversation")).not.toBeNull();

  // The decision's own diff pane stays beside the detail.
  expect(view.getAllByTestId("flow-diff-header")).toHaveLength(1);
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  expect(view.getByTestId("flow-decision-diff").textContent).toContain(TEXT_PATH);

  // A stop clears the panel and leaves the decision page open.
  flow.handleEvent({ type: "flowConversationStopped", decisionId: "decision-1" });
  await tick();
  expect(view.queryByTestId("flow-conversation")).toBeNull();
  expect(view.getByTestId("flow-decision-detail")).not.toBeNull();
});

test("selecting another file in a concept leaves the decision and its acceptance unchanged", async () => {
  seedFlow();
  flow.decisions = [{ ...flow.decisions[0]!, accepted: true }];
  const view = openTab("decision", "decision-1", "Move the diff rendering");
  await tick();

  // The concept page carries one review control set for the whole concept.
  for (const id of ["flow-decision-accept", "flow-decision-discuss", "flow-decision-refuse"]) {
    expect(view.getAllByTestId(id)).toHaveLength(1);
  }
  const before = JSON.stringify(flow.decisions);
  const files = view.getAllByTestId("flow-decision-file");
  expect(files).toHaveLength(2);

  await fireEvent.click(files[1]!);
  await tick();

  expect(JSON.stringify(flow.decisions)).toBe(before);
  expect(flow.decision("decision-1")?.accepted).toBe(true);
  expect(view.getByTestId("flow-decision-accept").textContent).toContain("Unaccept");
});
