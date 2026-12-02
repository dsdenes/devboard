import { afterEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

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
    goal: "Ship the diff view",
    decisions: "",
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
    widgets: [
      {
        id: "widget-1",
        category: "structure",
        concept: "Move the diff rendering",
        summary: "The diff view changes renderer",
        rationale: "One renderer for every pane",
        files: [TEXT_PATH, OMITTED_PATH],
        accepted: false,
      },
    ],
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
  });
}

function openTab(kind: string, resourceId: string, title: string) {
  return render(FlowMode, {
    props: {
      tab: { id: `${kind}:${resourceId}`, kind, resourceId, title },
      openTab: () => {},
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

test("an omitted file keeps its message and renders no diff body", async () => {
  seedFlow();
  const view = openFileTab(OMITTED_PATH);
  await tick();

  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");
  expect(view.container.querySelector(".diff-tailwindcss-wrapper")).toBeNull();
  expect(view.queryByTestId("flow-diff-layout")).toBeNull();
});

test("a widget detail keeps its right-side diff pane for every listed file", async () => {
  seedFlow();
  const view = openTab("widget", "widget-1", "Move the diff rendering");
  await tick();

  expect(view.getAllByTestId("flow-widget-file")).toHaveLength(2);
  expect(view.getAllByTestId("flow-diff-header")).toHaveLength(2);
  expect(view.getByText("Diff")).not.toBeNull();
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");
  expect(view.container.querySelectorAll(".split-fill").length).toBeGreaterThan(0);

  await fireEvent.click(view.getAllByTestId("flow-diff-layout")[0]!);
  await tick();
  expect(view.container.querySelector(".split-diff-view")).not.toBeNull();
});

// Keep the patch scoped to this file's lifetime.
afterEach(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
});

test("a conversation detail keeps its right-side diff pane for the widget's files", async () => {
  seedFlow();
  flow.conversation = { widgetId: "widget-1", messages: [], activity: [], question: null };
  const view = openTab("conversation", "widget-1", "Widget conversation");
  await tick();

  expect(view.getByText("Widget diff")).not.toBeNull();
  expect(view.getAllByTestId("flow-diff-header")).toHaveLength(2);
  expect(view.container.querySelector(".unified-diff-view")).not.toBeNull();
  expect(view.getByTestId("flow-diff-omitted").textContent).toContain("binary");

  await fireEvent.click(view.getAllByTestId("flow-diff-layout")[0]!);
  await tick();
  expect(view.container.querySelector(".split-diff-view")).not.toBeNull();
});
