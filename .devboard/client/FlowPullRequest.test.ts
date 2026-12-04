import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist.
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: FlowMode } = await import("./FlowMode.svelte");
const { flow } = await import("./lib/flow.svelte");
const { connection } = await import("./lib/connection.svelte");

beforeEach(() => {
  flow.sessionId = "flow-pr";
  flow.status = "stopped";
  flow.pr = null;
  flow.prError = null;
  flow.leftover = null;
  flow.files = [];
  flow.decisions = [];
  flow.checkpoints = [];
  flow.blockers = [];
  flow.steering = [];
  flow.question = null;
  flow.conversation = null;
});

afterEach(() => {
  cleanup();
});

function mount(): void {
  render(FlowMode, {
    props: {
      tab: {
        id: "pull-request",
        kind: "pull-request",
        resourceId: "pull-request",
        title: "Pull request",
      },
      openTab: () => {},
      closeTab: () => {},
    },
  });
}

function button(testid: string): HTMLButtonElement {
  const element = document.querySelector(`[data-testid="${testid}"]`);
  if (element === null) throw new Error(`no ${testid}`);
  return element as HTMLButtonElement;
}

test("the pull request page shows the forge, number, state, and the http(s) link", () => {
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "draft",
  };
  mount();

  const page = document.querySelector('[data-testid="flow-pr-page"]');
  expect(page?.getAttribute("data-state")).toBe("draft");
  const row = document.querySelector('[data-testid="flow-pr"]');
  expect(row?.textContent).toContain("github");
  expect(row?.textContent).toContain("#2348");
  expect(row?.textContent).toContain("draft");
  expect((document.querySelector('[data-testid="flow-pr-link"]') as HTMLAnchorElement).href).toBe(
    "https://github.com/dsdenes/devboard/pull/2348",
  );
});

test("a non-http pull request URL renders no link", () => {
  flow.pr = { forge: "gitlab", number: 7, url: "not a url", state: "live" };
  mount();

  expect(document.querySelector('[data-testid="flow-pr-link"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-pr"]')?.textContent).toContain("gitlab");
});

test("no pull request states so and disables all three controls", () => {
  mount();

  expect(document.body.textContent).toContain("No pull request yet.");
  expect(button("retry-flow-pr").disabled).toBe(true);
  expect(button("mark-flow-pr-ready").disabled).toBe(true);
  expect(button("merge-flow-pr").disabled).toBe(true);
});

test("the three controls keep their enabled, disabled, and dispatch rules", async () => {
  const sent: unknown[] = [];
  const previous = connection.send;
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  try {
    // Retry needs an error; Mark ready needs a stopped session with a draft.
    flow.pr = {
      forge: "github",
      number: 2348,
      url: "https://github.com/dsdenes/devboard/pull/2348",
      state: "draft",
    };
    mount();
    expect(button("retry-flow-pr").disabled).toBe(true);
    expect(button("mark-flow-pr-ready").disabled).toBe(false);
    expect(button("merge-flow-pr").disabled).toBe(true);
    expect(button("mark-flow-pr-ready").getAttribute("title")).toBeNull();
    expect(button("merge-flow-pr").getAttribute("title")).toBe(
      "Only a stopped session with a live PR can be merged.",
    );

    await fireEvent.click(button("mark-flow-pr-ready"));
    expect(sent).toEqual([{ type: "markFlowPrReady", number: 2348 }]);

    // Merge needs a stopped session with a live pull request.
    flow.pr = {
      forge: "github",
      number: 2348,
      url: "https://github.com/dsdenes/devboard/pull/2348",
      state: "live",
    };
    await tick();
    await fireEvent.click(button("merge-flow-pr"));
    expect(sent.at(-1)).toEqual({ type: "mergeFlowPr", number: 2348 });

    // Retry opens only with a pull request error and shows that error.
    flow.prError = "The forge refused the request.";
    await tick();
    await fireEvent.click(button("retry-flow-pr"));
    expect(sent.at(-1)).toEqual({ type: "retryFlowPr", number: 2348 });
    expect(document.querySelector('[data-testid="flow-pr-error"]')?.textContent?.trim()).toBe(
      "The forge refused the request.",
    );
  } finally {
    connection.send = previous;
  }
});

test("a merged session shows its leftover text", () => {
  flow.status = "merged";
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "merged",
  };
  flow.leftover = "The branch still carries one unmerged commit.";
  mount();

  expect(document.querySelector('[data-testid="flow-leftover"]')?.textContent?.trim()).toBe(
    "The branch still carries one unmerged commit.",
  );
});
