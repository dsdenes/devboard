import { afterEach, expect, jest, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the component and
// the testing library load after registration.
const { cleanup, render, within } = await import("@testing-library/svelte");
const { default: IssuesWorkspace } = await import("./IssuesWorkspace.svelte");
const { issues } = await import("../issues.svelte");

/** The overview tab, which holds the running-agent rows. */
const OVERVIEW = { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" };

/** The agents page, whose header carries the fleet's waiting count. */
const AGENTS = { id: "agents", kind: "agents", resourceId: "agents", title: "Agents" };

/** The page's clock while the row is on screen: five seconds into the run. */
const NOW = new Date("2026-11-01T00:00:05Z");

const QUESTION = {
  id: 7,
  message: "Which branch should the close land on?",
  options: [{ label: "main", recommended: true }],
};

/** A snapshot that lists one open issue worked by one running agent. */
function state(question: unknown): Record<string, unknown> {
  return {
    type: "issuesState",
    root: "/repo",
    lifecycle: "running",
    enabled: true,
    queue: [
      {
        number: 42,
        title: "Issue 42",
        url: "https://tracker.test/issues/42",
        createdAt: "2026-11-01T00:00:00Z",
        labels: [],
        handled: false,
        runId: null,
        agentRunId: "run-42",
      },
    ],
    runs: [],
    agents: [
      {
        runId: "run-42",
        issueNumber: 42,
        startedAt: "2026-11-01T00:00:00Z",
        question,
        acp: null,
      },
    ],
  };
}

/** A snapshot whose `count` agents all wait on the same question. */
function waiting(count: number): Record<string, unknown> {
  const snapshot = state(QUESTION);
  return {
    ...snapshot,
    agents: Array.from({ length: count }, (_, index) => ({
      runId: `run-${index + 1}`,
      issueNumber: index + 1,
      startedAt: "2026-11-01T00:00:00Z",
      question: QUESTION,
      acp: null,
    })),
  };
}

/** The one running-agent row, read by the run it names. */
function row(container: HTMLElement): HTMLElement {
  const found = container.querySelector<HTMLElement>('.issues-agent-row[data-run="run-42"]');
  if (found === null) throw new Error("the running-agent row did not render");
  return found;
}

/** The row's elapsed cell, the only per-second text on the surface. */
function elapsed(container: HTMLElement): string {
  return within(row(container)).getByTestId("issues-agent-row-elapsed").textContent?.trim() ?? "";
}

afterEach(() => {
  cleanup();
  issues.snapshot = null;
});

test("the row badges an open question and keeps its elapsed value ticking once answered", async () => {
  jest.useFakeTimers();
  jest.setSystemTime(NOW);
  try {
    issues.handleEvent(state(null));
    const view = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
    await Promise.resolve();

    // An agent with no question carries no badge, and the cell states its age.
    expect(within(row(view.container)).queryByText("needs answer")).toBeNull();
    expect(elapsed(view.container)).toBe("5s");

    // The same agent now waits on a question: the row names that state once.
    issues.handleEvent(state(QUESTION));
    await Promise.resolve();
    expect(within(row(view.container)).getByText("needs answer").textContent?.trim()).toBe(
      "needs answer",
    );
    expect(elapsed(view.container)).toBe("5s");

    // The page's own clock advances the cell; nothing else writes that text.
    jest.advanceTimersByTime(60_000);
    await Promise.resolve();
    expect(elapsed(view.container)).toBe("1m");

    // The answer clears the badge while the advanced elapsed value stays.
    issues.handleEvent(state(null));
    await Promise.resolve();
    expect(within(row(view.container)).queryByText("needs answer")).toBeNull();
    expect(elapsed(view.container)).toBe("1m");
  } finally {
    jest.useRealTimers();
  }
});

test("the row keeps its issue name after the closed issue leaves the queue", async () => {
  const snapshot = state(null);
  snapshot.queue = [];
  const agents = snapshot.agents as Array<Record<string, unknown>>;
  agents[0]!.title = "Keep the report form's column names";
  issues.handleEvent(snapshot);
  const view = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
  await Promise.resolve();

  // The queue no longer lists the issue, so the row's number is plain text;
  // the title its run started with is still the name the row shows.
  const title = row(view.container).querySelector(".issues-agent-row__title");
  expect(title?.textContent?.trim()).toBe("Keep the report form's column names");
  expect(row(view.container).querySelector(".issues-agent-row__issue a")).toBeNull();
});

test("the Agents header and the Overview badge word the waiting count identically", async () => {
  for (const [count, wording] of [
    [1, "1 needs an answer"],
    [3, "3 need an answer"],
  ] as const) {
    issues.handleEvent(waiting(count));

    const overview = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
    await Promise.resolve();
    const overviewBadge = within(overview.container).getByTestId("issues-overview-asking");
    const overviewText = overviewBadge.textContent?.trim();
    const overviewTitle = overviewBadge.getAttribute("title");
    cleanup();

    const header = render(IssuesWorkspace, { props: { tab: AGENTS } });
    await Promise.resolve();
    const headerText = within(header.container)
      .getByTestId("issues-agents-asking")
      .textContent?.trim();
    cleanup();

    expect(overviewText).toBe(wording);
    expect(overviewTitle).toBe(wording);
    expect(headerText).toBe(overviewText);
  }
});

test("the Overview row and the Agents card word an hour-plus run the same way", async () => {
  jest.useFakeTimers();
  jest.setSystemTime(NOW);
  try {
    for (const [ageMs, wording] of [
      [3_600_000, "1h 0m"],
      [7_500_000, "2h 5m"],
    ] as const) {
      const snapshot = state(null);
      const agents = snapshot.agents as Array<Record<string, unknown>>;
      agents[0]!.startedAt = new Date(NOW.getTime() - ageMs).toISOString();
      issues.handleEvent(snapshot);

      const overview = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
      await Promise.resolve();
      const rowText = elapsed(overview.container);
      cleanup();

      const card = render(IssuesWorkspace, { props: { tab: AGENTS } });
      await Promise.resolve();
      const meta = card.container.querySelector(".issues-agent__meta")?.textContent ?? "";
      cleanup();

      expect(rowText).toBe(wording);
      expect(meta).toContain(`${wording} elapsed`);
      expect(meta).not.toMatch(/\b(?:60|125)m\b/);
    }
  } finally {
    jest.useRealTimers();
  }
});

test("the row exposes its three controls in the order Tab reaches them", async () => {
  issues.handleEvent(state(null));
  const view = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
  await Promise.resolve();

  const item = view.container.querySelector(".issues-agent-summary__item");
  if (item === null) throw new Error("the running-agent row did not render");
  const controls = [...item.querySelectorAll("a, button")].map(
    (control) => `${control.tagName.toLowerCase()}.${control.classList[0] ?? ""}`,
  );

  // Tracker anchor, then the select button, then the per-row close command:
  // the packet's declared Tab order is the shipped DOM order, and no fourth
  // control rides along.
  expect(controls).toEqual([
    "a.issues-agent-row__issue",
    "button.issues-agent-row__open",
    "button.issues-agent-row__close",
  ]);
});

test("a titleless running issue renders no duplicate fallback", async () => {
  const snapshot = state(null);
  snapshot.queue = [];
  issues.handleEvent(snapshot);
  const view = render(IssuesWorkspace, { props: { tab: OVERVIEW } });
  await Promise.resolve();

  const item = view.container.querySelector(".issues-agent-summary__item");
  if (item === null) throw new Error("the running-agent row did not render");
  expect(item.querySelector(".issues-agent-row__title")).toBeNull();
  expect(item.querySelector(".issues-agent-row__issue")?.textContent?.trim()).toBe("#42");

  const select = item.querySelector(".issues-agent-row__open");
  if (select === null) throw new Error("the running-agent select control did not render");
  expect(select.getAttribute("aria-label")).toBe("Show issue #42");
});
