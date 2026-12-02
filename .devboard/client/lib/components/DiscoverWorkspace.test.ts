import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type {
  DiscoverAgentState,
  DiscoverSkill,
  DiscoverStatePayload,
  Glossary,
  GlossarySignificance,
  GlossaryUsage,
} from "../types";
import { REST_OPERATIONS } from "../rest-map";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

beforeAll(() => {
  if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();
});

afterAll(() => {
  if (GlobalRegistrator.isRegistered) GlobalRegistrator.unregister();
});

// Static imports evaluate before the DOM globals exist, so the component and
// the stores load after registration.
const { cleanup, fireEvent, render, waitFor } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: DiscoverWorkspace } = await import("./DiscoverWorkspace.svelte");
const { layout } = await import("../layout.svelte");
const { discover } = await import("../discover.svelte");
const { glossaryView } = await import("../discover-glossary-view.svelte");
const { connection } = await import("../connection.svelte");
const { DISCOVER_AGENTS } = await import("../../../lib/discover-agents.ts");

function agentStates(states: Record<string, string> = {}): DiscoverAgentState[] {
  return DISCOVER_AGENTS.map((descriptor) => {
    const state = states[descriptor.id] ?? "idle";
    const finished = state === "succeeded" || state === "failed";
    return {
      id: descriptor.id,
      label: descriptor.label,
      command: descriptor.command,
      state: state as DiscoverAgentState["state"],
      startedAt: state === "idle" ? null : "2026-11-02T15:20:23.238Z",
      endedAt: finished ? "2026-11-02T15:21:23.238Z" : null,
      error: state === "failed" ? "The analyzer could not read the forge." : null,
      prompt: null,
    };
  });
}

function payload(
  options: {
    states?: Record<string, string>;
    activeAgent?: string | null;
    runningAll?: boolean;
    glossaries?: Glossary[];
    usage?: GlossaryUsage;
    significance?: GlossarySignificance;
    cloning?: { url: string } | null;
    starting?: boolean;
    skills?: DiscoverSkill[];
    remoteAvailable?: boolean;
    retained?: DiscoverStatePayload["retained"];
    target?: DiscoverStatePayload["target"];
    repository?: string | null;
    interrupted?: boolean;
    error?: string | null;
  } = {},
): DiscoverStatePayload {
  const activeAgent = options.activeAgent ?? null;
  return {
    active: activeAgent !== null,
    starting: options.starting ?? false,
    runId: null,
    startedAt: activeAgent === null ? null : "2026-11-02T15:20:23.238Z",
    activeAgent,
    runningAll: options.runningAll ?? false,
    allFailed: null,
    agents: agentStates(options.states),
    interrupted: options.interrupted ?? false,
    stale: false,
    warnings: [],
    busy: null,
    error: options.error ?? null,
    remoteAvailable: options.remoteAvailable ?? false,
    retained: options.retained ?? [],
    repository: options.repository ?? null,
    target: options.target ?? { kind: "host" },
    cloning: options.cloning ?? null,
    manifest: null,
    freshness: null,
    sheet: null,
    dependencyRepositories: {},
    overviewLinks: {},
    prStyle: null,
    prKnowledge: null,
    glossaries: options.glossaries ?? [],
    glossaryUsage: options.usage ?? {},
    glossarySignificance: options.significance ?? {},
    decisions: [],
    skills: options.skills ?? [],
  };
}

function resetDiscover(): void {
  discover.state = null;
  discover.active = false;
  discover.activeAgent = null;
  discover.runningAll = false;
  discover.allFailed = null;
  discover.question = null;
  discover.agentQuestions = {};
  discover.activity = [];
  discover.error = null;
  discover.errorAgent = null;
  glossaryView.reset();
}

beforeEach(() => {
  resetDiscover();
  layout.mode = "discover";
});

afterEach(() => {
  cleanup();
  resetDiscover();
});

async function show(
  tab: { id: string; kind: string; resourceId: string; title: string },
  state: DiscoverStatePayload,
): Promise<void> {
  discover.handleEvent({ type: "discoverState", state });
  render(DiscoverWorkspace, { props: { tab } });
  await tick();
}

/** Renders with an open socket, so a refusal title names the server state, not the link. */
async function withOpenConnection(run: () => Promise<void>): Promise<void> {
  const previous = connection.state;
  connection.state = "open";
  try {
    await run();
  } finally {
    connection.state = previous;
  }
}

function bar(): Element {
  const element = document.querySelector('[data-testid="agent-activity-bar"]');
  if (element === null) throw new Error("the page renders no activity bar");
  return element;
}

function controlTestId(): string {
  const control = bar().querySelector('[data-testid="agent-activity-control"]');
  if (control === null) return "none";
  for (const id of [
    "discover-start",
    "discover-stop",
    "discover-agent-start",
    "discover-agent-stop",
  ]) {
    if (control.querySelector(`[data-testid="${id}"]`) !== null) return id;
  }
  return "none";
}

function controlCommand(): string {
  const element = bar().querySelector('[data-testid="agent-activity-control"] [data-command]');
  return element?.getAttribute("data-command") ?? "none";
}

function controlTitle(): string {
  const element = bar().querySelector('[data-testid="agent-activity-control"] [data-command]');
  return element?.getAttribute("title") ?? "none";
}

/** Activates the bar's control and returns exactly what it dispatched. */
async function activateControl(): Promise<unknown[]> {
  const previous = connection.send;
  const sent: unknown[] = [];
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  try {
    const control = bar().querySelector('[data-testid="agent-activity-control"] [data-command]');
    if (control === null) throw new Error("the page renders no control");
    await fireEvent.click(control);
    await tick();
    return sent;
  } finally {
    connection.send = previous;
  }
}

test("the Overview page owns the eight-agent Run all control", async () => {
  await show(
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    payload(),
  );
  expect(bar().getAttribute("aria-label")).toBe("Discover activity");
  expect(controlTestId()).toBe("discover-start");
  expect(controlCommand()).toBe("discover.start");
});

test("an individual page names the last run, its result, and its time", async () => {
  await show(
    { id: "pr-style", kind: "pr-style", resourceId: "pr-style", title: "PR Style" },
    payload({ states: { "discover-pr-style": "succeeded" } }),
  );
  const line = document.querySelector('[data-testid="discover-last-run-line"]');
  expect(line?.getAttribute("data-result")).toBe("succeeded");
  expect(line?.textContent?.trim()).toMatch(/^Last run succeeded /);
  expect(line?.getAttribute("title")).toBe("Succeeded 2026-11-02T15:21:23.238Z");
});

test("an individual page names a failed run and keeps its error in the tooltip", async () => {
  await show(
    { id: "pr-style", kind: "pr-style", resourceId: "pr-style", title: "PR Style" },
    payload({ states: { "discover-pr-style": "failed" } }),
  );
  const line = document.querySelector('[data-testid="discover-last-run-line"]');
  expect(line?.getAttribute("data-result")).toBe("failed");
  expect(line?.textContent?.trim()).toMatch(/^Last run failed /);
  expect(line?.getAttribute("title")).toBe(
    "Failed 2026-11-02T15:21:23.238Z: The analyzer could not read the forge.",
  );
});

test("an individual page that never ran says so", async () => {
  await show(
    {
      id: "pr-comment-knowledge",
      kind: "pr-comment-knowledge",
      resourceId: "pr-comment-knowledge",
      title: "PR Comment Knowledge",
    },
    payload(),
  );
  const line = document.querySelector('[data-testid="discover-last-run-line"]');
  expect(line?.getAttribute("data-result")).toBe("never");
  expect(line?.textContent?.trim()).toBe("Never run.");
});

test("the Overview page renders no individual last-run line", async () => {
  await show(
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    payload({ states: { "discover-pr-style": "succeeded" } }),
  );
  expect(document.querySelector('[data-testid="discover-last-run-line"]')).toBeNull();
});

test("the running Overview run stops through the quiet destructive control", async () => {
  await show(
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    payload(),
  );
  discover.runningAll = true;
  await tick();
  await waitFor(() => expect(controlTestId()).toBe("discover-stop"), { timeout: 5000 });
  const stop = bar().querySelector('[data-testid="discover-stop"]');
  expect(stop?.classList.contains("discover-run__stop")).toBe(true);
  expect(stop?.getAttribute("data-variant")).toBe("bare");
});

test("a single agent's live run never marks the Overview bar", async () => {
  await show(
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    payload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
    }),
  );
  discover.handleEvent({
    type: "discoverActivity",
    agent: "discover-pr-style",
    text: "- pr-style: measured the merged pull request sample.",
  });
  discover.handleEvent({
    type: "discoverQuestion",
    agent: "discover-pr-style",
    id: "q-1",
    message: "Which tier?",
    options: [{ id: "one", label: "One" }],
  });
  await tick();
  expect(bar().getAttribute("aria-label")).toBe("Discover activity");
  expect(
    bar().querySelector('[data-testid="agent-activity-dot"]')?.getAttribute("data-state"),
  ).toBe("idle");
  expect(bar().querySelector('[data-testid="agent-activity-last"]')?.textContent?.trim()).toBe(
    "No activity yet.",
  );
  expect(bar().querySelector('[data-testid="agent-activity-question"]')).toBeNull();
  expect(controlTestId()).toBe("discover-start");
  expect(document.querySelector('[data-testid="discover-start"]')?.hasAttribute("disabled")).toBe(
    true,
  );
});

test("the Run all suite paints the Overview bar running with its start time", async () => {
  await show(
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    payload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
      runningAll: true,
    }),
  );
  const dot = bar().querySelector('[data-testid="agent-activity-dot"]');
  expect(dot?.getAttribute("data-state")).toBe("running");
  expect(dot?.getAttribute("aria-label")).toBe(
    "Discover is running since 2026-11-02T15:20:23.238Z",
  );
});

test("a skill page is an artifact and offers no start or re-run", async () => {
  await show(
    {
      id: "pr-style-profile",
      kind: "skill",
      resourceId: "pr-style-profile",
      title: "PR Style",
    },
    payload({ states: { "discover-pr-style": "succeeded" } }),
  );
  expect(bar().getAttribute("aria-label")).toBe("PR Style activity");
  // The owning agent runs from its own Discovery page, not from its artifact.
  expect(controlTestId()).toBe("none");
  expect(
    bar().querySelector('[data-command="discover.agent.start.discover-pr-style"]'),
  ).toBeNull();
});

test("a skill page stops only its own running agent", async () => {
  await show(
    {
      id: "pr-style-profile",
      kind: "skill",
      resourceId: "pr-style-profile",
      title: "PR Style",
    },
    payload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
    }),
  );
  expect(controlTestId()).toBe("discover-agent-stop");
  expect(controlCommand()).toBe("discover.stop");
  expect(controlTitle()).toBe("Stop this discovery agent");
  const sent = await activateControl();
  expect(sent).toEqual([{ type: "stopDiscover" }]);
});

const PR_STYLE_SKILL_TAB = {
  id: "pr-style-profile",
  kind: "skill",
  resourceId: "pr-style-profile",
  title: "PR Style",
};

function skillPill(): Element {
  const pill = document.querySelector('[data-testid="discover-skill-state"]');
  if (pill === null) throw new Error("the skill page renders no state pill");
  return pill;
}

test("an unpublished skill page names a pending file instead of a missing one", async () => {
  await show(PR_STYLE_SKILL_TAB, payload({ skills: [] }));
  expect(skillPill().getAttribute("data-state")).toBe("pending");
  expect(skillPill().getAttribute("data-tone")).toBe("muted");
  expect(skillPill().textContent?.trim()).toBe("Not generated yet");
  expect(
    document.querySelector('[data-testid="discover-skill-pending"]')?.textContent,
  ).toContain("No Discover agent has generated this file yet.");
  expect(document.querySelector('[data-testid="discover-skill-text"]')).toBeNull();
});

test("a published skill whose live file is gone keeps the missing state", async () => {
  await show(
    PR_STYLE_SKILL_TAB,
    payload({
      skills: [
        { name: "pr-style-profile", state: "missing", baseline: null, live: null },
      ],
    }),
  );
  expect(skillPill().getAttribute("data-state")).toBe("missing");
  expect(skillPill().getAttribute("data-tone")).toBe("error");
  expect(skillPill().textContent?.trim()).toBe("Live file missing");
  expect(document.querySelector('[data-testid="discover-skill-pending"]')).toBeNull();
  expect(document.querySelector('[data-testid="discover-skill-text"]')?.textContent).toBe("");
});

test("a Run all suite stops the whole sequence from the running agent's page", async () => {
  await show(
    {
      id: "discover-pr-style",
      kind: "agent",
      resourceId: "discover-pr-style",
      title: "PR Style",
    },
    payload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
      runningAll: true,
    }),
  );
  expect(controlTestId()).toBe("discover-stop");
  expect(controlCommand()).toBe("discover.stop");
  expect(controlTitle()).toBe("Stop the Run all sequence");
  const sent = await activateControl();
  expect(sent).toEqual([{ type: "stopDiscover" }]);
  expect(Object.keys(REST_OPERATIONS)).toContain("stopDiscover");
});

test("the PR Style page starts the PR Style agent only", async () => {
  await show(
    {
      id: "pr-style",
      kind: "pr-style",
      resourceId: "pr-style",
      title: "PR Style",
    },
    payload(),
  );
  expect(bar().getAttribute("aria-label")).toBe("PR Style activity");
  expect(controlTestId()).toBe("discover-agent-start");
  expect(controlCommand()).toBe("discover.agent.start.discover-pr-style");
});

test("the PR Style page stops only its own running agent", async () => {
  await show(
    {
      id: "pr-style",
      kind: "pr-style",
      resourceId: "pr-style",
      title: "PR Style",
    },
    payload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
    }),
  );
  expect(controlTestId()).toBe("discover-agent-stop");
  expect(controlCommand()).toBe("discover.stop");
  expect(controlTitle()).toBe("Stop this discovery agent");
  const sent = await activateControl();
  expect(sent).toEqual([{ type: "stopDiscover" }]);
});

test("another agent's live run never marks the PR Style page", async () => {
  await show(
    {
      id: "pr-style",
      kind: "pr-style",
      resourceId: "pr-style",
      title: "PR Style",
    },
    payload({ states: { sheet: "running" }, activeAgent: "sheet" }),
  );
  discover.handleEvent({
    type: "discoverActivity",
    agent: "sheet",
    text: "- branching: defaultBranch main observed.",
  });
  await tick();
  const dot = bar().querySelector('[data-testid="agent-activity-dot"]');
  expect(dot?.getAttribute("data-state")).toBe("idle");
  expect(bar().querySelector('[data-testid="agent-activity-last"]')?.textContent?.trim()).toBe(
    "No activity yet.",
  );
  expect(controlTestId()).toBe("discover-agent-start");
  expect(controlCommand()).toBe("discover.agent.start.discover-pr-style");
});

test("the Glossary page starts the Glossary Agent only", async () => {
  await show(
    { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
    payload(),
  );
  expect(bar().getAttribute("aria-label")).toBe("Glossary Agent activity");
  expect(controlTestId()).toBe("discover-agent-start");
  expect(controlCommand()).toBe("discover.agent.start.discover-glossary");
});

test("the warnings page carries no run control", async () => {
  await show(
    { id: "warnings", kind: "warnings", resourceId: "warnings", title: "Warnings" },
    payload(),
  );
  expect(bar().getAttribute("aria-label")).toBe("Discover activity");
  expect(controlTestId()).toBe("none");
});

test("another agent's live run never marks the PR Style skill page", async () => {
  await show(
    {
      id: "pr-style-profile",
      kind: "skill",
      resourceId: "pr-style-profile",
      title: "PR Style",
    },
    payload({ states: { sheet: "running" }, activeAgent: "sheet" }),
  );
  discover.handleEvent({
    type: "discoverActivity",
    agent: "sheet",
    text: "- branching: defaultBranch main observed.",
  });
  await tick();
  const dot = bar().querySelector('[data-testid="agent-activity-dot"]');
  expect(dot?.getAttribute("data-state")).toBe("idle");
  expect(bar().querySelector('[data-testid="agent-activity-last"]')?.textContent?.trim()).toBe(
    "No activity yet.",
  );
  expect(controlTestId()).toBe("none");
});

test("an agent card keeps its own start control", async () => {
  await show(
    { id: "sheet", kind: "agent", resourceId: "sheet", title: "Data Sheet" },
    payload(),
  );
  expect(bar().getAttribute("aria-label")).toBe("Data Sheet activity");
  expect(controlTestId()).toBe("discover-agent-start");
  expect(controlCommand()).toBe("discover.agent.start.sheet");
});

test("a running clone disables the Overview start control", async () => {
  await withOpenConnection(async () => {
    await show(
      { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
      payload({ cloning: { url: "https://github.com/acme/repo" } }),
    );
    const start = document.querySelector('[data-testid="discover-start"]');
    expect(start?.hasAttribute("disabled")).toBe(true);
    expect(start?.getAttribute("title")).toBe("A repository clone is running");
  });
});

test("the clone-to-first-run handoff disables the Overview start control", async () => {
  await withOpenConnection(async () => {
    await show(
      { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
      payload({ starting: true }),
    );
    const start = document.querySelector('[data-testid="discover-start"]');
    expect(start?.hasAttribute("disabled")).toBe(true);
    expect(start?.getAttribute("title")).toBe("A Discover run is active");
  });
});

test("a running clone disables an agent's Start control", async () => {
  await withOpenConnection(async () => {
    await show(
      { id: "sheet", kind: "agent", resourceId: "sheet", title: "Data Sheet" },
      payload({ cloning: { url: "https://github.com/acme/repo" } }),
    );
    const start = document.querySelector('[data-testid="discover-agent-start"]');
    expect(start?.hasAttribute("disabled")).toBe(true);
    expect(start?.getAttribute("title")).toBe("A repository clone is running");
  });
});

test("the clone-to-first-run handoff disables an agent's Start control", async () => {
  await withOpenConnection(async () => {
    await show(
      { id: "sheet", kind: "agent", resourceId: "sheet", title: "Data Sheet" },
      payload({ starting: true }),
    );
    const start = document.querySelector('[data-testid="discover-agent-start"]');
    expect(start?.hasAttribute("disabled")).toBe(true);
    expect(start?.getAttribute("title")).toBe("A Discover run is active");
  });
});

test("a start latch armed on one agent never follows the operator to another agent", async () => {
  const previous = connection.state;
  const send = connection.send;
  connection.state = "open";
  // The latch's subject is the test's; the transport's own success is not.
  connection.send = () => true;
  try {
    discover.handleEvent({ type: "discoverState", state: payload() });
    const view = render(DiscoverWorkspace, {
      props: {
        tab: { id: "sheet", kind: "agent", resourceId: "sheet", title: "Data Sheet" },
      },
    });
    await tick();
    const start = document.querySelector('[data-testid="discover-agent-start"]');
    expect(start?.hasAttribute("disabled")).toBe(false);
    await fireEvent.click(start!);
    await tick();
    expect(start?.getAttribute("aria-busy")).toBe("true");
    expect(bar().querySelector('[data-testid="discover-agent-start"]')?.textContent?.trim()).toBe(
      "Starting…",
    );

    // Both agents report idle, so the evidence read alone would keep the latch:
    // the page's subject is what tells this control it no longer owns it.
    await view.rerender({
      tab: {
        id: "discover-pr-style",
        kind: "agent",
        resourceId: "discover-pr-style",
        title: "PR Style",
      },
    });
    await tick();
    const next = bar().querySelector('[data-testid="discover-agent-start"]');
    expect(next?.getAttribute("data-command")).toBe("discover.agent.start.discover-pr-style");
    expect(next?.hasAttribute("aria-busy")).toBe(false);
    expect(next?.textContent?.trim()).toBe("Start");
    expect(next?.hasAttribute("disabled")).toBe(false);
  } finally {
    connection.send = send;
    connection.state = previous;
  }
});

const PUBLISHED_GLOSSARY: Glossary = {
  boundedContext: "billing",
  titles: [{ language: "en", text: "Billing" }],
  concepts: [
    {
      id: "invoice",
      prefLabels: [{ language: "en", text: "Invoice" }],
      definitions: [{ language: "en", text: "A demand for payment." }],
      status: "active",
      origin: "observed",
      kind: "term",
    },
  ],
};

test("the Glossary page reports no published glossary before the agent has run", async () => {
  await show(
    { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
    payload({ glossaries: [] }),
  );
  const unpublished = document.querySelector('[data-testid="discover-glossary-unpublished"]');
  expect(unpublished?.textContent?.trim()).toBe(
    "No glossary is published. Start the Glossary Agent to collect one.",
  );
  expect(document.querySelector('[data-testid="discover-glossary-empty"]')).toBeNull();
  expect(unpublished?.querySelector("button")).toBeNull();
});

test("a published glossary keeps the no-match state and its Clear filters control", async () => {
  await show(
    { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
    payload({ glossaries: [PUBLISHED_GLOSSARY] }),
  );
  glossaryView.setSearch("absent term");
  await tick();
  expect(document.querySelector('[data-testid="discover-glossary-unpublished"]')).toBeNull();
  const filteredEmpty = document.querySelector('[data-testid="discover-glossary-empty"]');
  expect(filteredEmpty?.textContent).toContain(
    "No term matches the current search and significance filter. The glossary is published;",
  );
  const clear = filteredEmpty?.querySelector("button");
  expect(clear?.textContent?.trim()).toBe("Clear filters");
  await fireEvent.click(clear!);
  await tick();
  expect(document.querySelector('[data-testid="discover-glossary-empty"]')).toBeNull();
  expect(glossaryView.search).toBe("");
  expect(glossaryView.threshold).toBe(50);
  expect(glossaryView.significantOnly).toBe(true);
  expect(
    (document.querySelector('[data-testid="discover-glossary-search"]') as HTMLInputElement).value,
  ).toBe("");
});

const INVALIDATED_GLOSSARY: Glossary = {
  boundedContext: "billing",
  titles: [{ language: "en", text: "Billing" }],
  concepts: [
    {
      id: "invoice",
      prefLabels: [{ language: "en", text: "Invoice" }],
      definitions: [{ language: "en", text: "A demand for payment." }],
      status: "invalidated",
      origin: "observed",
      kind: "term",
    },
  ],
};

test("an all-invalidated glossary reports the rejection instead of a filter", async () => {
  await show(
    { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
    payload({ glossaries: [INVALIDATED_GLOSSARY] }),
  );
  expect(document.querySelector('[data-testid="discover-glossary-empty"]')).toBeNull();
  expect(document.querySelector('[data-testid="discover-glossary-unpublished"]')).toBeNull();
  const invalidated = document.querySelector('[data-testid="discover-glossary-invalidated"]');
  expect(invalidated?.textContent).toContain("Every recorded term was invalidated.");
  expect(invalidated?.querySelector("button")).toBeNull();
  const subtitle = document.body.textContent?.replace(/\s+/g, " ") ?? "";
  expect(subtitle).toContain("0 of 0 terms with no significance scores published");
});

test("a glossary row keeps its usage with the definition and paints its score", async () => {
  await show(
    { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
    payload({
      glossaries: [PUBLISHED_GLOSSARY],
      usage: {
        billing: {
          invoice: {
            count: 9,
            files: 3,
            examples: ["invoice_total", "sendInvoice", "InvoiceLine", "invoiceRef", "INVOICE_ID"],
          },
        },
      },
      significance: {
        billing: { invoice: { score: 72, reason: "Referenced from the billing module." } },
      },
    }),
  );
  const headers = [...document.querySelectorAll('[data-testid="discover-context"] thead th')].map(
    (header) => header.textContent?.trim(),
  );
  expect(headers).toEqual(["Term", "Significance", "Definition"]);

  const row = document.querySelector('[data-testid="discover-term"]');
  const cells = [...(row?.querySelectorAll("td") ?? [])];
  expect(cells[0]?.querySelector(".discover-term__name")?.textContent?.trim()).toBe("Invoice");
  expect(cells[1]?.querySelector(".discover-score__value")?.textContent?.trim()).toBe("72");
  expect(
    cells[1]?.querySelector<HTMLElement>(".discover-score__fill")?.style.width,
  ).toBe("72%");
  expect(cells[1]?.querySelector(".discover-score")?.getAttribute("title")).toBe(
    "Referenced from the billing module.",
  );

  // The definition cell owns both facts: the meaning, then the code that uses
  // the term. A separate trailing column would strand them far from the term.
  expect(cells[2]?.querySelector(".discover-term__definition")?.textContent?.trim()).toBe(
    "A demand for payment.",
  );
  expect(
    [...(cells[2]?.querySelectorAll(".discover-examples .code-chip") ?? [])].map((chip) =>
      chip.textContent?.trim(),
    ),
  ).toEqual(["invoice_total", "sendInvoice", "InvoiceLine"]);
  // The row names three identifiers and counts the rest: a chip wall would
  // outweigh the definition it annotates.
  const more = cells[2]?.querySelector(".discover-examples__more");
  expect(more?.textContent?.trim()).toBe("+2");
  expect(more?.getAttribute("title")).toBe("invoiceRef, INVOICE_ID");
});

const SAVED_URL = "https://github.com/acme/saved";
const savedTarget: DiscoverStatePayload["target"] = {
  kind: "remote",
  url: SAVED_URL,
  owner: "acme",
  repo: "saved",
  checkout: false,
};

function savedScopePayload(): DiscoverStatePayload {
  return payload({
    remoteAvailable: true,
    retained: [
      { url: SAVED_URL, owner: "acme", repo: "saved", completedAt: "2026-01-01T00:00:00.000Z" },
    ],
    target: savedTarget,
    repository: "acme/saved",
  });
}

const DISCOVER_PAGES = [
  { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
  { id: "glossary", kind: "glossary", resourceId: "discover-glossary", title: "Glossary" },
  { id: "pr-style", kind: "pr-style", resourceId: "pr-style", title: "PR Style" },
  {
    id: "pr-comment-knowledge",
    kind: "pr-comment-knowledge",
    resourceId: "pr-comment-knowledge",
    title: "PR Comment Knowledge",
  },
  { id: "warnings", kind: "warnings", resourceId: "warnings", title: "Warnings" },
  {
    id: "agent-sheet",
    kind: "agent",
    resourceId: "discover-sheet",
    title: "Data Sheet",
  },
  {
    id: "skill-glossary",
    kind: "skill",
    resourceId: "discover-glossary",
    title: "Glossary skill",
  },
];

test("the scope strip names the target on every page and edits it only on Overview", async () => {
  for (const page of DISCOVER_PAGES) {
    cleanup();
    await show(page, savedScopePayload());
    const strip = document.querySelector('[data-testid="discover-scope"]');
    expect(strip).not.toBeNull();
    const name = strip?.querySelector('[data-testid="discover-scope-name"]');
    const active = strip?.querySelector('.discover-remote__item[data-active="true"]');
    // One statement of the scope: the active row on the Overview, the line
    // everywhere else.
    expect(name?.textContent ?? active?.textContent ?? "").toContain(SAVED_URL);
    const controls = [
      "discover-remote-url",
      "discover-remote-start",
      "discover-remote-switch",
      "discover-remote-clear",
      "discover-remote-remove",
    ];
    if (page.kind === "overview") {
      for (const testid of controls) {
        expect(strip?.querySelector(`[data-testid="${testid}"]`)).not.toBeNull();
      }
      expect(name).toBeNull();
      expect(
        strip?.querySelector('[data-testid="discover-remote-start"]')?.textContent?.trim(),
      ).toBe("Save URL");
    } else {
      expect(name?.textContent?.trim()).toBe(SAVED_URL);
      for (const testid of controls) {
        expect(strip?.querySelector(`[data-testid="${testid}"]`)).toBeNull();
      }
    }
  }
});

test("a failed Discover action shows its concrete cause on a non-Overview page", async () => {
  await show(DISCOVER_PAGES[1]!, savedScopePayload());
  const message =
    "The repository clone failed: fatal: Authentication failed for " +
    "'https://github.com/acme/private/' (git exited with status 128).";
  discover.handleEvent({ type: "discoverError", message });
  await tick();

  const notice = document.querySelector('[data-testid="discover-error"]');
  expect(notice?.getAttribute("data-severity")).toBe("error");
  expect(notice?.textContent?.trim()).toBe(message);
  expect(document.querySelector('[data-testid="discover-remote-url"]')).toBeNull();
});

test("a served checkout names its project and shows no manual-target controls", async () => {
  await show(DISCOVER_PAGES[0]!, payload({ repository: "acme/host" }));
  const strip = document.querySelector('[data-testid="discover-scope"]');
  expect(
    strip?.querySelector('[data-testid="discover-scope-name"]')?.textContent?.trim(),
  ).toBe("acme/host");
  expect(strip?.querySelector('[data-testid="discover-remote-url"]')).toBeNull();
  expect(strip?.querySelector('[data-testid="discover-remote-start"]')).toBeNull();
  expect(strip?.querySelector('[data-testid="discover-remote-switch"]')).toBeNull();
  expect(strip?.querySelector('[data-testid="discover-remote-clear"]')).toBeNull();
});

test("an entered saved target shows every page's empty state", async () => {
  await show(DISCOVER_PAGES[0]!, savedScopePayload());
  expect(document.querySelector('[data-testid="discover-empty"]')).not.toBeNull();

  cleanup();
  await show(DISCOVER_PAGES[1]!, savedScopePayload());
  expect(document.querySelector('[data-testid="discover-glossary-unpublished"]')).not.toBeNull();

  cleanup();
  await show(DISCOVER_PAGES[2]!, savedScopePayload());
  expect(document.querySelector('[data-testid="discover-pr-style-empty"]')).not.toBeNull();

  cleanup();
  await show(DISCOVER_PAGES[3]!, savedScopePayload());
  expect(document.querySelector('[data-testid="discover-pr-knowledge-empty"]')).not.toBeNull();

  cleanup();
  await show(DISCOVER_PAGES[6]!, savedScopePayload());
  expect(document.querySelector('[data-testid="discover-skill-pending"]')).not.toBeNull();
});

test("every agent page's control reads Start for an entered saved target", async () => {
  for (const descriptor of DISCOVER_AGENTS) {
    cleanup();
    await show(
      {
        id: `agent-${descriptor.id}`,
        kind: "agent",
        resourceId: descriptor.id,
        title: descriptor.label,
      },
      savedScopePayload(),
    );
    const control = document.querySelector(
      '[data-testid="agent-activity-control"] [data-testid="discover-agent-start"]',
    );
    expect(control?.textContent?.trim()).toBe("Start");
    expect(control?.getAttribute("data-command")).toBe(`discover.agent.start.${descriptor.id}`);
  }
});
