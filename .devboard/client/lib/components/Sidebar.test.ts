import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { DiscoverSkill, DiscoverStatePayload, Glossary } from "../types";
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
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: Sidebar } = await import("./Sidebar.svelte");
const { layout } = await import("../layout.svelte");
const { discover } = await import("../discover.svelte");
const { goal, goalSkills } = await import("../goal.svelte");
const { goalDrafts } = await import("../goal-drafts.svelte");
const { issues } = await import("../issues.svelte");
const { flow } = await import("../flow.svelte");
const { agents } = await import("../agents.svelte");
const { delivery, DELIVERY_MODE_LABELS } = await import("../delivery.svelte");
const { saveFeedback } = await import("../save-feedback.svelte");
const { connection } = await import("../connection.svelte");
const { SKILL_TABS } = await import("../discover-format");
const { DISCOVER_AGENTS } = await import("../../../lib/discover-agents.ts");

const AGENT_IDS = DISCOVER_AGENTS.map((agent) => agent.id);
const SKILL_TABS_BY_AGENT: Record<string, string[]> = {
  sheet: [],
  "discover-testing-strategy": ["discover-testing-strategy"],
  "discover-naming-conventions": ["discover-naming-conventions"],
  "discover-coding-conventions": ["discover-coding-conventions"],
  "discover-architecture-boundaries": ["discover-architecture-boundaries"],
  "discover-glossary": ["glossary", "discover-glossary"],
  "discover-pr-style": ["pr-style", "pr-style-profile"],
  "discover-pr-knowledge": ["pr-comment-knowledge", "pr-comment-knowledge-skill"],
};
const DISCOVER_TAB_IDS = [
  "overview",
  "glossary",
  "pr-style",
  "pr-comment-knowledge",
  "discover-testing-strategy",
  "discover-naming-conventions",
  "discover-coding-conventions",
  "discover-architecture-boundaries",
  "discover-glossary",
  "pr-style-profile",
  "pr-comment-knowledge-skill",
];

function discoverPayload(options: {
  states?: Record<string, string>;
  activeAgent?: string | null;
  runningAll?: boolean;
  allFailed?: string | null;
  skills?: DiscoverSkill[];
  glossaries?: Glossary[];
} = {}): DiscoverStatePayload {
  const states = options.states ?? {};
  return {
    active: options.activeAgent !== undefined && options.activeAgent !== null,
    runId: null,
    startedAt: null,
    activeAgent: options.activeAgent ?? null,
    runningAll: options.runningAll ?? false,
    allFailed: options.allFailed ?? null,
    agents: AGENT_IDS.map((id) => {
      const state = states[id] ?? "idle";
      const finished = state === "succeeded" || state === "failed";
      return {
        id,
        label: id,
        command: `/${id}`,
        state: state as "idle" | "running" | "succeeded" | "failed",
        startedAt: state === "idle" ? null : "2026-11-02T15:20:23.238Z",
        endedAt: finished ? "2026-11-02T15:21:23.238Z" : null,
        error: state === "failed" ? "The agent stopped." : null,
        prompt: null,
      };
    }),
    interrupted: false,
    stale: false,
    warnings: [],
    busy: null,
    error: null,
    remoteAvailable: false,
    retained: [],
    repository: null,
    target: { kind: "host" },
    cloning: null,
    manifest: {},
    freshness: null,
    sheet: { name: "fixture" },
    dependencyRepositories: {},
    overviewLinks: {},
    prStyle: null,
    prKnowledge: null,
    glossaries: options.glossaries ?? [],
    glossaryUsage: {},
    glossarySignificance: {},
    decisions: [],
    skills: options.skills ?? SKILL_TABS.filter((tab) => tab.skill !== null).map((tab) => ({
      name: tab.skill ?? "",
      state:
        tab.skill === "pr-style-profile" ? ("missing" as const) : ("generated" as const),
      baseline: "",
      live: "",
    })),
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
}

function resetStores(): void {
  resetDiscover();
  goal.runState = "idle";
  goal.runFile = null;
  goal.runTitle = null;
  goal.manualRunActive = false;
  goal.question = null;
  goalSkills.skillsPrepActive = false;
  goal.lifecycle = { stage: "goal", pass: 1, work: null, paused: false };
  goal.lifecycleSeen = false;
  goalSkills.skills = [];
  goal.lanes = [];
  goal.runningLanes = 0;
  issues.snapshot = null;
  issues.agentActivity = {};
  goalDrafts.draftRuns = {};
  goalDrafts.drafts = [];
  flow.status = "none";
  flow.sessionId = null;
  flow.decisionBoard = "";
  flow.decisions = [];
  flow.files = [];
  flow.checkpoints = [];
  flow.blockers = [];
  flow.question = null;
  flow.pr = null;
  layout.flowMenu = { sessionId: null, collapsed: [] };
  agents.snapshots = {};
  delivery.reset();
  saveFeedback.dismiss();
  layout.activeTab = {
    goal: "overview",
    issues: "overview",
    flow: "overview",
    discover: "overview",
    devboard: "tools",
  };
  layout.mode = "goal";
}

beforeEach(resetStores);
afterEach(() => {
  cleanup();
  resetStores();
});

function mount(): void {
  render(Sidebar, { props: { openTab: () => {} } });
}

/** A complete background-agent snapshot for the sidebar's own reads. */
function backgroundSnapshot(
  id: string,
  label: string,
  availability: { state: "enabled" | "disabled"; reason: string | null },
): (typeof agents.snapshots)[string] {
  return {
    id,
    label,
    description: "",
    scope: "repository",
    lifecycle: "stopped",
    paused: false,
    enabled: false,
    owned: false,
    attached: false,
    cadence: null,
    availability,
    limits: { maxPerHour: null, maxPending: null },
    issues: [],
    documentation: [],
    releases: [],
    pending: 0,
    sync: { state: "ok", at: null, error: null },
    detail: { panel: "activity", scanId: null, entries: [] },
    notice: null,
    error: null,
    timer: null,
    workers: [],
    peers: 0,
  } as unknown as (typeof agents.snapshots)[string];
}

async function showDiscover(payload: DiscoverStatePayload): Promise<void> {
  discover.handleEvent({ type: "discoverState", state: payload });
  layout.mode = "discover";
  mount();
  await tick();
}

function discoverRunStates(): {
  tabs: Record<string, string | null>;
  agents: Record<string, string | null>;
} {
  const tabs: Record<string, string | null> = {};
  for (const element of document.querySelectorAll('[data-testid="discover-tab"]')) {
    const id = element.getAttribute("data-tab") ?? "";
    if (DISCOVER_TAB_IDS.includes(id)) tabs[id] = element.getAttribute("data-run-state");
  }
  const agentStates: Record<string, string | null> = {};
  for (const element of document.querySelectorAll('[data-testid="discover-agent-tab"]')) {
    agentStates[element.getAttribute("data-agent") ?? ""] = element.getAttribute("data-run-state");
  }
  return { tabs, agents: agentStates };
}

function expectedRunningFor(agent: string): { tabs: string[]; agents: string[] } {
  return { tabs: SKILL_TABS_BY_AGENT[agent] ?? [], agents: [agent] };
}

function expectOnlyRunning(
  states: { tabs: Record<string, string | null>; agents: Record<string, string | null> },
  runningAgents: string[],
  runningTabs: string[],
): void {
  for (const id of AGENT_IDS) {
    expect(states.agents[id]).toBe(runningAgents.includes(id) ? "running" : "idle");
  }
  for (const id of DISCOVER_TAB_IDS) {
    expect(states.tabs[id]).toBe(runningTabs.includes(id) ? "running" : "idle");
  }
}

/** Dispatches one bubbling keydown and reports whether the handler cancelled it. */
function pressKey(element: Element, key: string): boolean {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

function badgeText(element: Element | null): string {
  if (element === null) return "";
  const run = element.querySelector(
    '[data-testid="run-state-badge"], [data-testid="discover-running"]',
  );
  if (run !== null) return run.textContent?.trim() ?? "";
  return element.querySelector(".badge")?.textContent?.trim() ?? "";
}

test("each single Discover agent marks only its own entries", async () => {
  for (const agent of AGENT_IDS) {
    cleanup();
    resetStores();
    const { tabs, agents: agentStates } = expectedRunningFor(agent);
    await showDiscover(
      discoverPayload({
        states: { [agent]: "running" },
        activeAgent: agent,
      }),
    );
    expectOnlyRunning(discoverRunStates(), agentStates, tabs);
  }
});

test("a PR Style run marks the page and the skill and nothing else", async () => {
  await showDiscover(
    discoverPayload({ states: { "discover-pr-style": "running" }, activeAgent: "discover-pr-style" }),
  );
  const states = discoverRunStates();
  expectOnlyRunning(states, ["discover-pr-style"], ["pr-style", "pr-style-profile"]);
  expect(states.tabs.overview).toBe("idle");
  expect(states.tabs.glossary).toBe("idle");
  expect(states.tabs["discover-glossary"]).toBe("idle");
  expect(badgeText(document.querySelector('[data-tab="overview"]'))).toBe("");
  expect(badgeText(document.querySelector('[data-tab="overview"] .badge'))).toBe("");
});

test("a sheet-only run marks only the Data Sheet entry", async () => {
  await showDiscover(discoverPayload({ states: { sheet: "running" }, activeAgent: "sheet" }));
  expectOnlyRunning(discoverRunStates(), ["sheet"], []);
  expect(discoverRunStates().tabs.overview).toBe("idle");
});

test("each Discover entry names its last run, its result, and when it ran", async () => {
  await showDiscover(
    discoverPayload({
      states: {
        "discover-pr-style": "succeeded",
        "discover-glossary": "failed",
        sheet: "running",
      },
      activeAgent: "sheet",
    }),
  );
  const lastRun = (selector: string) =>
    document.querySelector(`${selector} [data-testid="discover-last-run"]`);

  const style = lastRun('[data-testid="discover-agent-tab"][data-agent="discover-pr-style"]');
  expect(style?.getAttribute("data-result")).toBe("succeeded");
  expect(style?.textContent?.trim()).toMatch(/^Last run succeeded /);
  expect(style?.getAttribute("title")).toBe("Succeeded 2026-11-02T15:21:23.238Z");

  const glossary = lastRun('[data-testid="discover-agent-tab"][data-agent="discover-glossary"]');
  expect(glossary?.getAttribute("data-result")).toBe("failed");
  expect(glossary?.textContent?.trim()).toMatch(/^Last run failed /);
  expect(glossary?.getAttribute("title")).toBe(
    "Failed 2026-11-02T15:21:23.238Z: The agent stopped.",
  );

  const sheet = lastRun('[data-testid="discover-agent-tab"][data-agent="sheet"]');
  expect(sheet?.getAttribute("data-result")).toBe("running");
  expect(sheet?.textContent?.trim()).toMatch(/^Running · started /);
  expect(sheet?.getAttribute("title")).toBe("Started 2026-11-02T15:20:23.238Z");

  const never = lastRun(
    '[data-testid="discover-agent-tab"][data-agent="discover-pr-knowledge"]',
  );
  expect(never?.getAttribute("data-result")).toBe("never");
  expect(never?.textContent?.trim()).toBe("Never run");

  const section = lastRun('[data-testid="discover-tab"][data-tab="pr-style"]');
  expect(section?.getAttribute("data-result")).toBe("succeeded");
  const skill = lastRun('[data-testid="discover-tab"][data-tab="pr-style-profile"]');
  expect(skill?.getAttribute("data-result")).toBe("succeeded");
  expect(lastRun('[data-testid="discover-tab"][data-tab="overview"]')).toBeNull();
});

test("a waiting agent names the question in its last-run line", async () => {
  await showDiscover(
    discoverPayload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
    }),
  );
  discover.handleEvent({
    type: "discoverQuestion",
    agent: "discover-pr-style",
    id: "q-3",
    message: "Which branch?",
    options: [{ id: "one", label: "One" }],
  });
  await tick();
  const line = document.querySelector(
    '[data-testid="discover-agent-tab"][data-agent="discover-pr-style"] [data-testid="discover-last-run"]',
  );
  expect(line?.getAttribute("data-result")).toBe("answer");
  expect(line?.textContent?.trim()).toMatch(/^Waiting for an answer · started /);
});

test("the Run all suite marks the Overview and its current step while it runs", async () => {
  await showDiscover(
    discoverPayload({
      states: { "discover-naming-conventions": "running", sheet: "succeeded" },
      activeAgent: "discover-naming-conventions",
      runningAll: true,
    }),
  );
  const states = discoverRunStates();
  expect(states.tabs.overview).toBe("running");
  expect(states.agents["discover-naming-conventions"]).toBe("running");
  expect(states.tabs["discover-naming-conventions"]).toBe("running");
  expect(states.agents.sheet).toBe("idle");
  expect(states.agents["discover-testing-strategy"]).toBe("idle");
  expect(states.tabs.glossary).toBe("idle");
  expect(
    document.querySelector('[data-tab="overview"] [data-testid="discover-running"]')?.textContent?.trim(),
  ).toBe("running");
});

test("a succeeded Run all leaves every Discover entry idle", async () => {
  await showDiscover(
    discoverPayload({
      states: Object.fromEntries(AGENT_IDS.map((id) => [id, "succeeded"])),
      runningAll: false,
      allFailed: null,
    }),
  );
  expectOnlyRunning(discoverRunStates(), [], []);
});

test("a failed Run all leaves its step and the Overview failed and later agents idle", async () => {
  await showDiscover(
    discoverPayload({
      states: {
        sheet: "succeeded",
        "discover-glossary": "succeeded",
        "discover-testing-strategy": "succeeded",
        "discover-naming-conventions": "failed",
      },
      allFailed: "discover-naming-conventions",
    }),
  );
  const states = discoverRunStates();
  expect(states.tabs.overview).toBe("failed");
  expect(states.agents["discover-naming-conventions"]).toBe("failed");
  expect(states.tabs["discover-naming-conventions"]).toBe("failed");
  expect(states.agents["discover-coding-conventions"]).toBe("idle");
  expect(states.tabs["discover-coding-conventions"]).toBe("idle");
  expect(states.agents.sheet).toBe("idle");
  const overviewBadge = document.querySelector('[data-tab="overview"] [data-testid="discover-running"]');
  expect(overviewBadge?.textContent?.trim()).toBe("failed");
  expect(overviewBadge?.getAttribute("data-tone")).toBe("error");
});

test("a suite question marks the Overview and the asking step answer", async () => {
  await showDiscover(
    discoverPayload({ states: { sheet: "running" }, activeAgent: "sheet", runningAll: true }),
  );
  discover.handleEvent({
    type: "discoverQuestion",
    agent: "sheet",
    id: "q-1",
    message: "Which tier?",
    options: [{ id: "one", label: "One" }],
  });
  await tick();
  const states = discoverRunStates();
  expect(states.tabs.overview).toBe("answer");
  expect(states.agents.sheet).toBe("answer");
  expect(states.agents["discover-pr-style"]).toBe("idle");
  expect(document.querySelector('[data-tab="overview"] [data-testid="discover-running"]')?.textContent?.trim()).toBe(
    "answer",
  );
});

test("a single agent's question never marks the Overview", async () => {
  await showDiscover(
    discoverPayload({
      states: { "discover-pr-style": "running" },
      activeAgent: "discover-pr-style",
    }),
  );
  discover.handleEvent({
    type: "discoverQuestion",
    agent: "discover-pr-style",
    id: "q-2",
    message: "Which branch?",
    options: [{ id: "one", label: "One" }],
  });
  await tick();
  const states = discoverRunStates();
  expect(states.tabs.overview).toBe("idle");
  expect(states.agents["discover-pr-style"]).toBe("answer");
  expect(states.tabs["pr-style"]).toBe("answer");
  expect(states.tabs["pr-style-profile"]).toBe("answer");
});

test("idle entries render no run badge and the skill's missing meta survives", async () => {
  await showDiscover(discoverPayload());
  for (const element of document.querySelectorAll("[data-run-state]")) {
    expect(element.getAttribute("data-run-state")).toBe("idle");
    expect(element.querySelector('[data-testid="run-state-badge"]')).toBeNull();
  }
  const prStyleSkill = document.querySelector('[data-tab="pr-style-profile"]');
  expect(prStyleSkill?.getAttribute("data-state")).toBe("missing");
  expect(prStyleSkill?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe("missing");
});

const ONE_TERM_GLOSSARY: Glossary = {
  boundedContext: "billing",
  titles: [{ language: "en", text: "Billing" }],
  concepts: [
    {
      id: "invoice",
      prefLabels: [{ language: "en", text: "Invoice" }],
      status: "active",
      origin: "observed",
      kind: "term",
    },
  ],
};

/** The Glossary entry's trailing meta, or null while it renders none. */
function glossaryMeta(): string | null {
  const meta = document.querySelector('[data-tab="glossary"] .sidebar-item__meta');
  return meta?.textContent?.trim() ?? null;
}

/** The Glossary entry's last-run line. */
function glossaryLastRun(): Element | null {
  return document.querySelector('[data-tab="glossary"] [data-testid="discover-last-run"]');
}

test("the Glossary entry omits its zero count while its run is live", async () => {
  await showDiscover(
    discoverPayload({ states: { "discover-glossary": "running" }, activeAgent: "discover-glossary" }),
  );
  expect(glossaryMeta()).toBeNull();
  expect(glossaryLastRun()?.getAttribute("data-result")).toBe("running");
  expect(glossaryLastRun()?.textContent?.trim()).toMatch(/^Running · started /);
});

test("the Glossary entry keeps a published count while its run is live", async () => {
  await showDiscover(
    discoverPayload({
      states: { "discover-glossary": "running" },
      activeAgent: "discover-glossary",
      glossaries: [ONE_TERM_GLOSSARY],
    }),
  );
  expect(glossaryMeta()).toBe("1 term");
});

test("a waiting Glossary question does not restore the zero count", async () => {
  await showDiscover(
    discoverPayload({ states: { "discover-glossary": "running" }, activeAgent: "discover-glossary" }),
  );
  discover.handleEvent({
    type: "discoverQuestion",
    agent: "discover-glossary",
    id: "q-glossary",
    message: "Which context?",
    options: [{ id: "one", label: "One" }],
  });
  await tick();
  expect(glossaryLastRun()?.getAttribute("data-result")).toBe("answer");
  expect(glossaryLastRun()?.textContent?.trim()).toMatch(/^Waiting for an answer · started /);
  expect(glossaryMeta()).toBeNull();
});

test("an idle Glossary entry still reports its zero count", async () => {
  await showDiscover(discoverPayload());
  expect(glossaryMeta()).toBe("0 terms");
});

test("an unpublished skill row reads Not generated yet on the muted tone", async () => {
  await showDiscover(
    discoverPayload({ skills: [{ name: "discover-glossary", state: "generated", baseline: "", live: "" }] }),
  );
  const prStyleSkill = document.querySelector('[data-tab="pr-style-profile"]');
  expect(prStyleSkill?.getAttribute("data-state")).toBe("pending");
  const meta = prStyleSkill?.querySelector(".sidebar-item__meta");
  expect(meta?.textContent?.trim()).toBe("Not generated yet");
  expect(meta?.hasAttribute("data-tone")).toBe(false);
  const glossarySkill = document.querySelector('[data-tab="discover-glossary"]');
  expect(glossarySkill?.getAttribute("data-state")).toBe("generated");
  expect(glossarySkill?.querySelector(".sidebar-item__meta")).toBeNull();
});

test("no Discover entry is a tab outside a tablist and the open page stays current", async () => {
  await showDiscover(discoverPayload());
  const sidebar = document.querySelector('[data-testid="sidebar"]');
  expect(sidebar).not.toBeNull();
  const orphaned = [...sidebar!.querySelectorAll('[role="tab"]')].filter(
    (element) => element.closest('[role="tablist"]') === null,
  );
  expect(orphaned.map((element) => element.getAttribute("data-testid"))).toEqual([]);

  for (const label of ["Discover sections", "Discovery", "Skills"]) {
    const group = sidebar!.querySelector(`section[aria-label="${label}"]`);
    expect(group).not.toBeNull();
    expect(group!.querySelectorAll('[role="tab"], [aria-selected]').length).toBe(0);
    const entries = [...group!.querySelectorAll<HTMLButtonElement>(".sidebar-item")];
    expect(entries.length).toBeGreaterThan(0);
    for (const entry of entries) {
      expect(entry.tagName).toBe("BUTTON");
      expect(entry.hasAttribute("aria-current")).toBe(true);
    }
  }

  expect(document.querySelector('[data-tab="overview"]')?.getAttribute("aria-current")).toBe("true");
  layout.activeTab.discover = "discover-glossary";
  await tick();
  expect(document.querySelector('[data-tab="overview"]')?.getAttribute("aria-current")).not.toBe("true");
  expect(document.querySelector('[data-tab="discover-glossary"]')?.getAttribute("aria-current")).toBe(
    "true",
  );
});

test("the Goal lanes group keeps its lane tabs owned by one tablist", async () => {
  goal.lanes = [
    {
      id: "lane-a",
      kind: "implementation",
      epic: { number: 7, title: "Epic", url: "" },
      record: null,
      attempt: 1,
      status: "running",
      activity: [],
      question: null,
    },
  ];
  layout.mode = "goal";
  mount();
  await tick();
  const tablist = document.querySelector('[role="tablist"][aria-label="Agent lanes"]');
  expect(tablist).not.toBeNull();
  const tabs = [...tablist!.querySelectorAll('[role="tab"]')];
  expect(tabs.length).toBe(1);
  expect(tabs[0]?.closest('[role="tablist"]')).toBe(tablist);
  expect(tabs[0]?.getAttribute("aria-selected")).toBe("false");
  layout.activeTab.goal = "lane:lane-a";
  await tick();
  expect(document.querySelector('[data-testid="lane-tab"]')?.getAttribute("aria-selected")).toBe(
    "true",
  );
});

test("the Goal lanes header counts running and retrying work", async () => {
  const lane = (id: string, status: "running" | "retrying" | "closed") => ({
    id,
    kind: "implementation" as const,
    epic: { number: Number(id.slice(-1)), title: `Epic ${id}`, url: "" },
    record: null,
    attempt: 1,
    status,
    activity: [],
    question: null,
  });
  goal.lanes = [
    lane("lane-1", "running"),
    lane("lane-2", "running"),
    lane("lane-3", "retrying"),
    lane("lane-4", "closed"),
  ];
  goal.runningLanes = 2;
  layout.mode = "goal";
  mount();
  await tick();
  const title = document.querySelector('[data-testid="lane-tabs"] .sidebar-group__title');
  expect(title?.textContent?.replace(/\s+/g, " ").trim()).toBe("Lanes 2 running · 1 retrying");
});

test("the Goal lane tablist keeps one roving tab stop and answers arrow, Home, and End", async () => {
  goal.lanes = [
    {
      id: "lane-a",
      kind: "implementation",
      epic: { number: 1, title: "Epic one", url: "" },
      record: null,
      attempt: 1,
      status: "running",
      activity: [],
      question: null,
    },
    {
      id: "lane-b",
      kind: "implementation",
      epic: { number: 2, title: "Epic two", url: "" },
      record: null,
      attempt: 1,
      status: "running",
      activity: [],
      question: null,
    },
    {
      id: "lane-c",
      kind: "implementation",
      epic: { number: 3, title: "Epic three", url: "" },
      record: null,
      attempt: 1,
      status: "paused",
      activity: [],
      question: null,
    },
  ];
  layout.mode = "goal";
  const opened: string[] = [];
  render(Sidebar, {
    props: {
      openTab: (_mode, tab) => {
        opened.push(tab.id);
        layout.activeTab.goal = tab.id;
      },
    },
  });
  await tick();
  const tabs = (): HTMLButtonElement[] => [
    ...document.querySelectorAll<HTMLButtonElement>('[data-testid="lane-tab"]'),
  ];

  // With no lane open, the first lane carries the single Tab stop.
  expect(tabs().map((tab) => tab.getAttribute("tabindex"))).toEqual(["0", "-1", "-1"]);
  expect(tabs().map((tab) => tab.getAttribute("aria-controls"))).toEqual([
    "lane-panel",
    "lane-panel",
    "lane-panel",
  ]);

  layout.activeTab.goal = "lane:lane-b";
  await tick();
  expect(tabs().map((tab) => tab.getAttribute("tabindex"))).toEqual(["-1", "0", "-1"]);

  const first = tabs()[0];
  const second = tabs()[1];
  const last = tabs()[2];
  if (first === undefined || second === undefined || last === undefined) {
    throw new Error("the lane tablist rendered fewer than three tabs");
  }
  second.focus();
  expect(document.activeElement).toBe(second);

  expect(pressKey(second, "ArrowDown")).toBe(true);
  expect(document.activeElement).toBe(last);
  expect(opened.at(-1)).toBe("lane:lane-c");

  expect(pressKey(last, "ArrowDown")).toBe(true);
  expect(document.activeElement).toBe(first);
  expect(opened.at(-1)).toBe("lane:lane-a");

  expect(pressKey(first, "ArrowUp")).toBe(true);
  expect(document.activeElement).toBe(last);
  expect(opened.at(-1)).toBe("lane:lane-c");

  expect(pressKey(last, "Home")).toBe(true);
  expect(document.activeElement).toBe(first);
  expect(opened.at(-1)).toBe("lane:lane-a");

  expect(pressKey(first, "End")).toBe(true);
  expect(document.activeElement).toBe(last);
  expect(opened.at(-1)).toBe("lane:lane-c");

  const openedCount = opened.length;
  expect(pressKey(last, "Tab")).toBe(false);
  expect(opened.length).toBe(openedCount);
});

test("the Goal entries read only the Goal store", async () => {
  goalSkills.skills = [{ name: "fixture-conventions", description: "Fixture.", state: "generated" }];
  goalSkills.skillsPrepActive = true;
  layout.mode = "goal";
  mount();
  await tick();
  const skills = document.querySelector('[data-testid="goal-skills-open"]');
  expect(skills?.getAttribute("data-run-state")).toBe("running");
  expect(badgeText(skills)).toBe("running");
  expect(document.querySelector('[data-testid="goal-skill"]')).toBeNull();

  goal.question = { id: "prep", message: "Which standard?", options: [] };
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "answer",
  );
  goal.question = null;
  goalSkills.skillsPrepActive = false;
  goal.runState = "active";
  goal.runFile = "0003-dense-tables.md";
  goal.runTitle = "Dense tables";
  goal.manualRunActive = true;
  await tick();
  const implementation = document.querySelector('[data-testid="open-implementation"]');
  expect(implementation?.getAttribute("data-run-state")).toBe("running");
  expect(implementation?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe("manual");
  expect(badgeText(implementation)).toBe("running");

  discover.handleEvent({
    type: "discoverState",
    state: discoverPayload({ states: { sheet: "running" }, activeAgent: "sheet", runningAll: true }),
  });
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "running",
  );
  expect(document.querySelector('[data-testid="goal-skills-open"]')?.getAttribute("data-run-state")).toBe(
    "idle",
  );

  goal.question = { id: "q", message: "Which record?", options: [] };
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "answer",
  );
  expect(badgeText(document.querySelector('[data-testid="open-implementation"]'))).toBe("answer");

  goal.question = null;
  goal.runState = "idle";
  goal.manualRunActive = false;
  goal.lifecycle = { stage: "implementation", pass: 1, work: null, paused: false };
  goal.lifecycleSeen = true;
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "running",
  );
  goal.lifecycle = { stage: "implementation", pass: 1, work: null, paused: true };
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "idle",
  );
  expect(badgeText(document.querySelector('[data-testid="open-implementation"]'))).toBe("");

  goal.lanes = [
    {
      id: "lane-a",
      kind: "implementation",
      epic: { number: 7, title: "Epic", url: "" },
      record: null,
      attempt: 1,
      status: "running",
      activity: [],
      question: { id: "lane-q", message: "Which epic?", options: [] },
    },
  ];
  await tick();
  expect(document.querySelector('[data-testid="open-implementation"]')?.getAttribute("data-run-state")).toBe(
    "answer",
  );
  expect(badgeText(document.querySelector('[data-testid="open-implementation"]'))).toBe("answer");
  goal.lanes = [];
});

test("the Issues entries read only the issues snapshot and draft runs", async () => {
  layout.mode = "issues";
  issues.snapshot = {
    present: true,
    repo: "fixture",
    root: "/fixture",
    lifecycle: "running",
    enabled: true,
    paused: false,
    attached: false,
    worker: null,
    poll: null,
    queue: [],
    runs: [],
    agents: [],
    cooldowns: {},
    lastError: null,
    lastExitCode: null,
    finishedAt: null,
    notice: null,
    updatedAt: null,
  };
  mount();
  await tick();
  const overview = () => document.querySelector('[data-testid="open-issues-overview"]');
  const drafts = () => document.querySelector('[data-testid="open-issues-drafts"]');
  expect(overview()?.getAttribute("data-run-state")).toBe("running");
  expect(drafts()?.getAttribute("data-run-state")).toBe("idle");

  issues.snapshot.agents = [
    { runId: "run-1", issueNumber: 7, startedAt: "2026-01-01T00:00:00.000Z", question: { id: "q", message: "Which?", options: [] }, acp: null },
  ];
  await tick();
  expect(overview()?.getAttribute("data-run-state")).toBe("answer");
  expect(badgeText(overview())).toBe("answer");

  issues.snapshot.agents = [];
  issues.snapshot.lifecycle = "failed";
  await tick();
  expect(overview()?.getAttribute("data-run-state")).toBe("failed");

  goalDrafts.draftRuns = {
    "/a.md": { status: "running", path: "/a.md", startedAt: "2026-01-01T00:00:00.000Z", finishedAt: null, error: null, activity: [], question: null },
  };
  await tick();
  expect(drafts()?.getAttribute("data-run-state")).toBe("running");
  expect(badgeText(drafts())).toBe("running");

  goalDrafts.draftRuns = {
    "/a.md": { status: "running", path: "/a.md", startedAt: "2026-01-01T00:00:00.000Z", finishedAt: null, error: null, activity: [], question: { id: "q", message: "Which?", options: [] } },
  };
  await tick();
  expect(drafts()?.getAttribute("data-run-state")).toBe("answer");

  goalDrafts.draftRuns = {
    "/old.md": { status: "failed", path: "/old.md", startedAt: "2026-01-01T00:00:00.000Z", finishedAt: "2026-01-01T00:01:00.000Z", error: "boom", activity: [], question: null },
    "/new.md": { status: "succeeded", path: "/new.md", startedAt: "2026-01-01T00:02:00.000Z", finishedAt: "2026-01-01T00:03:00.000Z", error: null, activity: [], question: null },
  };
  await tick();
  expect(drafts()?.getAttribute("data-run-state")).toBe("idle");

  goalDrafts.draftRuns = {
    "/old.md": { status: "failed", path: "/old.md", startedAt: "2026-01-01T00:00:00.000Z", finishedAt: "2026-01-01T00:01:00.000Z", error: "boom", activity: [], question: null },
  };
  await tick();
  expect(drafts()?.getAttribute("data-run-state")).toBe("failed");
  expect(badgeText(drafts())).toBe("failed");

  discover.handleEvent({
    type: "discoverState",
    state: discoverPayload({ states: { sheet: "running" }, activeAgent: "sheet", runningAll: true }),
  });
  await tick();
  expect(overview()?.getAttribute("data-run-state")).toBe("failed");
  expect(drafts()?.getAttribute("data-run-state")).toBe("failed");
});

test("Flow mode orders the board and its decisions before the three new groups", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-1";
  flow.status = "running";
  flow.question = null;
  flow.pr = null;
  flow.prs = [];
  flow.decisions = [
    {
      id: "w1",
      category: "contract",
      concept: "The decision concept",
      summary: "The decision summary",
      files: [],
      accepted: false,
    },
  ];
  flow.blockers = [
    { id: "b1", timestamp: "2026-11-01T00:00:00.000Z", text: "Blocked", dismissed: false },
  ];
  mount();
  await tick();

  const labels = [
    ...document.querySelectorAll('.sidebar-group[aria-label="Flow surfaces"] .sidebar-item__label'),
  ].map((entry) => entry.textContent?.trim());
  expect(labels).toEqual([
    "Overview",
    "Decision board",
    "The decision concept",
    "Changed files",
    "Commits",
    "Pull request",
    "Pull request",
    "Goal",
    "History",
  ]);

  const headers = [
    ...document.querySelectorAll(
      '[data-testid="flow-files-group-header"], [data-testid="flow-commits-group-header"], [data-testid="flow-pr-group-header"]',
    ),
  ];
  expect(headers.map((header) => header.getAttribute("data-testid"))).toEqual([
    "flow-files-group-header",
    "flow-commits-group-header",
    "flow-pr-group-header",
  ]);
  const decisionRow = document.querySelector('[data-command="flow.decision.open.w1"]');
  const goalRow = document.querySelector('[data-command="open.flow.flow-goal"]');
  expect(
    (decisionRow as Node).compareDocumentPosition(headers[0] as Node) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    (headers[2] as Node).compareDocumentPosition(goalRow as Node) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  const implementation = document.querySelector(
    '[data-command="open.flow.overview"][data-run-state]',
  );
  expect(implementation?.getAttribute("data-run-state")).toBe("running");

  for (const removed of [
    "open.flow.implementation",
    "open.flow.steering",
    "flow.blocker.open.b1",
  ]) {
    expect(document.querySelector(`[data-command="${removed}"]`)).toBeNull();
  }

  flow.question = { id: "q", message: "Which?", options: [] };
  await tick();
  expect(implementation?.getAttribute("data-run-state")).toBe("answer");
  expect(badgeText(implementation as Element)).toBe("answer");
});

test("Changed files is a folder tree whose file rows carry one status letter", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-tree";
  flow.files = [
    { path: "src/a.ts", status: "modified", insertions: 2, deletions: 1, diff: "" },
    { path: "src/lib/deep/file.ts", status: "added", insertions: 4, deletions: 0, diff: "" },
    { path: "docs/readme.md", status: "deleted", insertions: 0, deletions: 3, diff: "" },
    { path: "root.txt", status: "renamed", insertions: 1, deletions: 1, diff: "" },
  ];
  mount();
  await tick();

  const rows = [
    ...document.querySelectorAll(
      '[data-testid="flow-files-tree"] [data-testid="flow-file-tree-folder"], [data-testid="flow-files-tree"] [data-testid="flow-file-tree-file"]',
    ),
  ];
  expect(rows.map((row) => row.getAttribute("data-path"))).toEqual([
    "docs",
    "docs/readme.md",
    "src",
    "src/lib",
    "src/lib/deep",
    "src/lib/deep/file.ts",
    "src/a.ts",
    "root.txt",
  ]);

  const files = [
    ...document.querySelectorAll('[data-testid="flow-file-tree-file"]'),
  ].map((row) => [
    row.getAttribute("data-path"),
    row.querySelector(".sidebar-item__label")?.textContent?.trim(),
    row.querySelector(".badge")?.textContent?.trim(),
  ]);
  expect(files).toEqual([
    ["docs/readme.md", "readme.md", "D"],
    ["src/lib/deep/file.ts", "file.ts", "A"],
    ["src/a.ts", "a.ts", "M"],
    ["root.txt", "root.txt", "R"],
  ]);

  const header = document.querySelector('[data-testid="flow-files-group-header"]');
  expect(header?.getAttribute("aria-expanded")).toBe("true");
  expect(header?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe("4");

  const src = () =>
    document.querySelector('[data-testid="flow-file-tree-folder"][data-path="src"]');
  await fireEvent.click(src() as Element);
  await tick();
  expect(src()?.getAttribute("aria-expanded")).toBe("false");
  expect(document.querySelector('[data-path="src/a.ts"]')).toBeNull();
  expect(document.querySelector('[data-path="src/lib/deep/file.ts"]')).toBeNull();
  expect(document.querySelector('[data-path="docs/readme.md"]')).not.toBeNull();

  await fireEvent.click(src() as Element);
  await tick();
  expect(src()?.getAttribute("aria-expanded")).toBe("true");
  expect(document.querySelector('[data-path="src/a.ts"]')).not.toBeNull();
  expect(document.querySelector('[data-path="src/lib/deep/file.ts"]')).not.toBeNull();
});

test("the Changed files group collapses and expands from its header", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-collapse";
  flow.files = [{ path: "src/a.ts", status: "modified", insertions: 1, deletions: 0, diff: "" }];
  mount();
  await tick();

  const header = () => document.querySelector('[data-testid="flow-files-group-header"]');
  expect(header()?.getAttribute("aria-expanded")).toBe("true");
  await fireEvent.click(header() as Element);
  await tick();
  expect(header()?.getAttribute("aria-expanded")).toBe("false");
  expect(document.querySelector('[data-testid="flow-files-tree"]')).toBeNull();
  expect(document.querySelector('[data-path="src/a.ts"]')).toBeNull();
  // A collapsed group keeps its header and its count.
  expect(header()?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe("1");

  await fireEvent.click(header() as Element);
  await tick();
  expect(header()?.getAttribute("aria-expanded")).toBe("true");
  expect(document.querySelector('[data-path="src/a.ts"]')).not.toBeNull();
});

test("the Changed files tree reads as structure and expands or collapses at once", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-tree-expansion";
  flow.files = [
    { path: "src/a.ts", status: "modified", insertions: 2, deletions: 1, diff: "" },
    { path: "src/lib/deep/file.ts", status: "added", insertions: 4, deletions: 0, diff: "" },
    { path: "docs/readme.md", status: "deleted", insertions: 0, deletions: 3, diff: "" },
    { path: "root.txt", status: "renamed", insertions: 1, deletions: 1, diff: "" },
  ];
  mount();
  await tick();

  const folder = (path: string) =>
    document.querySelector(`[data-testid="flow-file-tree-folder"][data-path="${path}"]`);
  const file = (path: string) =>
    document.querySelector(`[data-testid="flow-file-tree-file"][data-path="${path}"]`);
  const padding = (row: Element | null) => (row as HTMLElement | null)?.style.paddingLeft;

  // Directory rows carry their own muted style; files do not.
  expect(folder("src")?.classList.contains("sidebar-item--folder")).toBe(true);
  expect(folder("src/lib")?.classList.contains("sidebar-item--folder")).toBe(true);
  expect(file("src/a.ts")?.classList.contains("sidebar-item--folder")).toBe(false);

  // Every row starts inside the group header and grows one step per depth.
  expect(padding(folder("docs"))).toBe("18px");
  expect(padding(folder("src"))).toBe("18px");
  expect(padding(folder("src/lib"))).toBe("30px");
  expect(padding(file("src/a.ts"))).toBe("30px");
  expect(padding(file("root.txt"))).toBe("18px");
  expect(padding(file("src/lib/deep/file.ts"))).toBe("54px");

  const expansion = () => document.querySelector('[data-testid="flow-files-expansion"]');
  expect(expansion()?.getAttribute("aria-label")).toBe("Collapse all folders");
  await fireEvent.click(expansion() as Element);
  await tick();
  expect(folder("src")?.getAttribute("aria-expanded")).toBe("false");
  expect(document.querySelector('[data-path="src/lib"]')).toBeNull();
  expect(document.querySelector('[data-path="src/a.ts"]')).toBeNull();
  expect(document.querySelector('[data-path="src/lib/deep/file.ts"]')).toBeNull();
  // The group stays open, so the list and the control stay reachable.
  expect(document.querySelector('[data-testid="flow-files-tree"]')).not.toBeNull();
  expect(expansion()?.getAttribute("aria-label")).toBe("Expand all folders");

  // A closed group opens with every folder when the control is pressed.
  const groupHeader = document.querySelector(
    '[data-testid="flow-files-group-header"]',
  ) as Element;
  await fireEvent.click(groupHeader);
  await tick();
  expect(document.querySelector('[data-testid="flow-files-tree"]')).toBeNull();
  await fireEvent.click(expansion() as Element);
  await tick();
  expect(document.querySelector('[data-testid="flow-files-tree"]')).not.toBeNull();
  expect(folder("src")?.getAttribute("aria-expanded")).toBe("true");
  expect(folder("src/lib")?.getAttribute("aria-expanded")).toBe("true");
  expect(document.querySelector('[data-path="src/lib/deep/file.ts"]')).not.toBeNull();
  expect(expansion()?.getAttribute("aria-label")).toBe("Collapse all folders");
});

test("the Commits group carries the commit count, rows, and its toggle", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-commits";
  flow.checkpoints = [
    {
      id: "cp-1",
      timestamp: "2026-11-01T01:00:00.000Z",
      summary: "One checkpoint summary",
      files: [],
      commit: "abcdef1",
      verification: "passed",
    },
  ];
  mount();
  await tick();

  const header = () => document.querySelector('[data-testid="flow-commits-group-header"]');
  expect(header()?.getAttribute("aria-expanded")).toBe("true");
  expect(header()?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe("1");
  const row = document.querySelector('[data-testid="flow-commit-row"]');
  expect(row?.textContent).toContain("abcdef1");
  expect(row?.textContent).toContain("One checkpoint summary");
  expect(row?.querySelector(".badge")?.textContent?.trim()).toBe("passed");

  await fireEvent.click(header() as Element);
  await tick();
  expect(header()?.getAttribute("aria-expanded")).toBe("false");
  expect(document.querySelector('[data-testid="flow-commit-row"]')).toBeNull();
});

test("the Pull request group holds one row that opens the pull request page", async () => {
  layout.mode = "flow";
  flow.sessionId = "flow-pr";
  flow.status = "stopped";
  flow.pr = {
    forge: "github",
    number: 2348,
    url: "https://github.com/dsdenes/devboard/pull/2348",
    state: "draft",
  };
  const opened: Array<[string, string]> = [];
  render(Sidebar, {
    props: { openTab: (mode, tab) => opened.push([mode, tab.id]) },
  });
  await tick();

  const header = () => document.querySelector('[data-testid="flow-pr-group-header"]');
  const row = () => document.querySelector('[data-testid="flow-pr-row"]');
  expect(header()?.getAttribute("aria-expanded")).toBe("true");
  expect(row()?.textContent?.trim()).toBe("#2348 draft pending");
  await fireEvent.click(row() as Element);
  expect(opened).toEqual([["flow", "pull-request:2348"]]);

  await fireEvent.click(header() as Element);
  await tick();
  expect(header()?.getAttribute("aria-expanded")).toBe("false");
  expect(row()).toBeNull();

  flow.pr = null;
  await fireEvent.click(header() as Element);
  await tick();
  expect(row()?.textContent?.trim()).toBe("Pull request");
});

test("no Flow session shows the three groups with zero counts and their empty texts", async () => {
  layout.mode = "flow";
  flow.sessionId = null;
  flow.files = [];
  flow.checkpoints = [];
  flow.pr = null;
  mount();
  await tick();

  for (const [testid, count] of [
    ["flow-files-group-header", "0"],
    ["flow-commits-group-header", "0"],
  ] as const) {
    const header = document.querySelector(`[data-testid="${testid}"]`);
    expect(header?.getAttribute("aria-expanded")).toBe("true");
    expect(header?.querySelector(".sidebar-item__meta")?.textContent?.trim()).toBe(count);
  }
  expect(document.body.textContent).toContain("No changed files.");
  expect(document.body.textContent).toContain("No commits.");
  expect(document.querySelector('[data-testid="flow-files-expansion"]')).toBeNull();
  expect(document.querySelector('[data-testid="flow-pr-row"]')?.textContent?.trim()).toBe(
    "Pull request",
  );
});

test("each background-agent entry follows its own lifecycle and no Discover run", async () => {
  layout.mode = "devboard";
  const descriptors = agents.descriptors;
  const lifecycles: Record<string, string> = {
    running: "running",
    starting: "running",
    failed: "failed",
    stopped: "idle",
    stopping: "idle",
  };
  const cycle = ["running", "starting", "failed", "stopped", "stopping"];
  agents.snapshots = Object.fromEntries(
    descriptors.map((descriptor, index) => [
      descriptor.id,
      {
        id: descriptor.id,
        label: descriptor.label,
        description: "",
        scope: "repository",
        lifecycle: cycle[index % cycle.length],
        enabled: true,
        owned: true,
        attached: false,
        cadence: { minutes: 30, lastRunAt: null, nextRunAt: null },
        limits: { maxPerHour: null, maxPending: null },
        issues: [],
        documentation: [],
        pending: 0,
        sync: { state: "ok", lastSyncAt: null, error: null },
        detail: { panel: "activity", entries: [], text: "" },
      } as unknown as (typeof agents.snapshots)[string],
    ]),
  );
  mount();
  await tick();
  for (const descriptor of descriptors) {
    const button = document.querySelector(`[data-testid="open-devboard-${descriptor.id}"]`);
    const lifecycle = String(agents.lifecycle(descriptor.id));
    expect(button?.getAttribute("data-run-state")).toBe(lifecycles[lifecycle]);
    expect(
      button?.querySelector(`[data-testid="agent-state-${descriptor.id}"]`)?.getAttribute("data-run-state"),
    ).toBe(lifecycles[lifecycle]);
  }

  discover.handleEvent({
    type: "discoverState",
    state: discoverPayload({ states: { sheet: "running" }, activeAgent: "sheet", runningAll: true }),
  });
  await tick();
  for (const descriptor of descriptors) {
    const button = document.querySelector(`[data-testid="open-devboard-${descriptor.id}"]`);
    expect(button?.getAttribute("data-run-state")).toBe(lifecycles[String(agents.lifecycle(descriptor.id))]);
  }
});

test("a project-gated background agent stays visible, disabled, and states its reason", async () => {
  layout.mode = "devboard";
  const reason =
    "Deploy on main runs only on host projects; this project is the harness source checkout.";
  agents.snapshots = {
    "deploy-on-main": backgroundSnapshot("deploy-on-main", "Deploy on main", {
      state: "disabled",
      reason,
    }),
  };
  const opened: Array<[string, string]> = [];
  render(Sidebar, {
    props: { openTab: (mode, tab) => opened.push([mode, tab.id]) },
  });
  await tick();

  const entry = document.querySelector('[data-testid="open-devboard-deploy-on-main"]');
  expect(entry).not.toBeNull();
  expect(entry?.getAttribute("aria-disabled")).toBe("true");
  expect(entry?.getAttribute("title")).toBe(reason);
  expect(
    entry?.querySelector('[data-testid="agent-gate-deploy-on-main"]')?.textContent?.trim(),
  ).toBe(reason);
  // The sidebar never carries a Start control; the entry still opens its page.
  expect(document.querySelector('[data-testid="agent-start"]')).toBeNull();
  await fireEvent.click(entry as Element);
  expect(opened).toEqual([["devboard", "deploy-on-main"]]);
});

test("an enabled background agent keeps its unmarked sidebar entry", async () => {
  layout.mode = "devboard";
  agents.snapshots = {
    scout: backgroundSnapshot("scout", "Auto Scout", { state: "enabled", reason: null }),
  };
  mount();
  await tick();

  const entry = document.querySelector('[data-testid="open-devboard-scout"]');
  expect(entry).not.toBeNull();
  expect(entry?.getAttribute("aria-disabled")).toBeNull();
  expect(entry?.hasAttribute("title")).toBe(false);
  expect(entry?.querySelector('[data-testid="agent-gate-scout"]')).toBeNull();
  expect(document.querySelector('[data-testid="agent-start"]')).toBeNull();
});

test("the Devboard group lists Resources directly after Complexity", async () => {
  layout.mode = "devboard";
  mount();
  await tick();
  const labels = [
    ...document.querySelectorAll('[data-testid="devboard-tab"] .sidebar-item__label'),
  ].map((entry) => entry.textContent?.trim());
  expect(labels.slice(0, 5)).toEqual([
    "MCP tools",
    "OMP commands",
    "Skills",
    "Complexity",
    "Resources",
  ]);
  for (const command of [
    "devboard.tab.commands",
    "devboard.tab.complexity",
    "devboard.tab.resources",
  ]) {
    const entry = document.querySelector(
      `[data-testid="devboard-tab"][data-command="${command}"]`,
    );
    expect(entry).not.toBeNull();
  }
});

test("the deploy sidebar count is the history rows, not the filed issues", async () => {
  layout.mode = "devboard";
  agents.snapshots = {
    "deploy-on-main": backgroundSnapshot("deploy-on-main", "Deploy on main", {
      state: "enabled",
      reason: null,
    }) as (typeof agents.snapshots)[string],
  };
  agents.snapshots["deploy-on-main"] = {
    ...agents.snapshots["deploy-on-main"],
    issues: [
      {
        title: "one filed issue",
        category: "deploy",
        createdAt: "2026-11-03T10:15:00.000Z",
        url: "https://example.test/issues/1",
        state: "pending",
        version: null,
      },
    ],
    deploys: [
      {
        id: "run-2",
        commit: "bbbbbbb",
        startedAt: "2026-11-04T10:00:00.000Z",
        endedAt: "2026-11-04T10:05:00.000Z",
        state: "failed",
        commits: 2,
      },
      {
        id: "run-1",
        commit: "aaaaaaa",
        startedAt: "2026-11-03T09:00:00.000Z",
        endedAt: "2026-11-03T09:05:00.000Z",
        state: "succeeded",
        commits: 0,
      },
    ],
  } as (typeof agents.snapshots)[string];
  mount();
  await tick();

  expect(
    document.querySelector('[data-testid="agent-count-deploy-on-main"]')?.textContent?.trim(),
  ).toBe("2");
});

test("a background-agent row states its count before its state word", async () => {
  layout.mode = "devboard";
  agents.snapshots = {
    "deploy-on-main": backgroundSnapshot("deploy-on-main", "Deploy on main", {
      state: "enabled",
      reason: null,
    }) as (typeof agents.snapshots)[string],
  };
  mount();
  await tick();

  const row = document.querySelector('[data-testid="open-devboard-deploy-on-main"]');
  expect(row).not.toBeNull();
  const trailing = [...(row as HTMLElement).children]
    .filter(
      (child) =>
        child.classList.contains("sidebar-item__meta") || child.classList.contains("badge"),
    )
    .map((child) => child.textContent?.trim());
  expect(trailing).toEqual(["0", "stopped"]);
  expect((row as HTMLElement).textContent?.replace(/\s+/g, " ").trim()).toBe(
    "Deploy on main 0 stopped",
  );
});

/** A project payload with the delivery fields the server sends. */
function projectPayload(
  mode: "merge" | "pull-request",
  state: "enabled" | "disabled" = "enabled",
  reason: string | null = null,
  requestId?: number,
): Record<string, unknown> {
  const frame: Record<string, unknown> = {
    type: "project",
    path: "/fixture/repo",
    deliveryMode: mode,
    deliveryModeAvailability: { state, reason },
  };
  if (requestId !== undefined) frame.requestId = requestId;
  return frame;
}

function deliveryToggle(): HTMLButtonElement {
  const toggle = document.querySelector('[data-testid="delivery-mode-toggle"]');
  expect(toggle).not.toBeNull();
  return toggle as HTMLButtonElement;
}

function stubSend(): unknown[] {
  const sent: unknown[] = [];
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  return sent;
}

test("the delivery switch is one row immediately above Background agents", async () => {
  layout.mode = "devboard";
  delivery.handleEvent(projectPayload("merge"));
  mount();
  await tick();

  const groups = [...document.querySelectorAll(".sidebar-group")].map((group) =>
    group.getAttribute("aria-label"),
  );
  const deliveryIndex = groups.indexOf("Delivery mode");
  expect(deliveryIndex).toBeGreaterThanOrEqual(0);
  expect(groups[deliveryIndex + 1]).toBe("Background agents");

  const group = document.querySelector('[data-testid="sidebar-delivery-mode"]');
  expect(group?.getAttribute("aria-label")).toBe("Delivery mode");
  expect(group?.querySelectorAll('[data-testid="delivery-mode-toggle"]').length).toBe(1);
  expect(document.querySelector('[data-testid="delivery-mode-merge"]')).toBeNull();
  expect(document.querySelector('[data-testid="delivery-mode-pull-request"]')).toBeNull();

  const toggle = deliveryToggle();
  expect(toggle.tagName).toBe("BUTTON");
  expect(toggle.getAttribute("role")).toBe("switch");
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(toggle.getAttribute("data-mode")).toBe("merge");
  expect(toggle.getAttribute("aria-label")).toBe(`Delivery mode: ${DELIVERY_MODE_LABELS.merge}`);
  expect(toggle.textContent?.replace(/\s+/g, " ").trim()).toBe(
    `${DELIVERY_MODE_LABELS.merge} ${DELIVERY_MODE_LABELS["pull-request"]}`,
  );
  expect(toggle.getAttribute("title")).toBe(`Switch to ${DELIVERY_MODE_LABELS["pull-request"]}`);
  const mergeOption = toggle.querySelector('[data-testid="delivery-mode-merge-label"]');
  const pullOption = toggle.querySelector('[data-testid="delivery-mode-pull-request-label"]');
  expect(mergeOption?.textContent?.trim()).toBe(DELIVERY_MODE_LABELS.merge);
  expect(pullOption?.textContent?.trim()).toBe(DELIVERY_MODE_LABELS["pull-request"]);
  expect(mergeOption?.getAttribute("data-active")).toBe("true");
  expect(pullOption?.getAttribute("data-active")).toBe("false");
  expect(toggle.querySelectorAll('[data-testid="delivery-mode-track"]').length).toBe(1);
  expect(toggle.querySelectorAll('[data-testid="delivery-mode-thumb"]').length).toBe(1);

  // An initial project frame is neither a pending save nor a confirmation.
  expect(document.querySelector('[data-testid="delivery-mode-saving"]')).toBeNull();
  expect(document.querySelector('[data-testid="save-feedback"]')).toBeNull();
});

test("a delivery activation flips optimistically and confirms the save", async () => {
  layout.mode = "devboard";
  delivery.handleEvent(projectPayload("merge"));
  mount();
  await tick();
  const toggle = deliveryToggle();

  const previous = connection.send;
  const sent = stubSend();
  try {
    await fireEvent.click(toggle);
    const save = delivery.pending;
    if (save === null) throw new Error("the activation dispatched no pending save");
    expect(sent).toEqual([
      { type: "setDeliveryMode", mode: "pull-request", requestId: save.requestId },
    ]);
    // The confirmed mode waits for the server; the switch already shows it.
    expect(delivery.mode).toBe("merge");
    expect(toggle.getAttribute("data-mode")).toBe("pull-request");
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    expect(toggle.getAttribute("aria-label")).toBe(
      `Delivery mode: ${DELIVERY_MODE_LABELS["pull-request"]}`,
    );
    expect(
      toggle
        .querySelector('[data-testid="delivery-mode-merge-label"]')
        ?.getAttribute("data-active"),
    ).toBe("false");
    expect(
      toggle
        .querySelector('[data-testid="delivery-mode-pull-request-label"]')
        ?.getAttribute("data-active"),
    ).toBe("true");
    expect(toggle.textContent?.replace(/\s+/g, " ").trim()).toBe(
      `${DELIVERY_MODE_LABELS.merge} ${DELIVERY_MODE_LABELS["pull-request"]}`,
    );
    expect(
      document.querySelector('[data-testid="delivery-mode-saving"]')?.textContent?.trim(),
    ).toBe("Saving…");

    await fireEvent.click(toggle);
    expect(sent.length).toBe(1);

    delivery.handleEvent(projectPayload("pull-request", "enabled", null, save.requestId));
    await tick();
    expect(document.querySelector('[data-testid="delivery-mode-saving"]')).toBeNull();
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    const feedback = document.querySelector('[data-testid="save-feedback"]');
    expect(feedback?.getAttribute("data-scope")).toBe("delivery.mode");
    expect(feedback?.getAttribute("role")).toBe("status");
    expect(feedback?.getAttribute("aria-live")).toBe("polite");
    expect(feedback?.textContent?.trim()).toBe("Delivery mode saved: Open pull request.");
    expect(feedback?.querySelector("svg")).not.toBeNull();
  } finally {
    connection.send = previous;
  }
});

test("a refused delivery save restores the previous mode and shows the error", async () => {
  layout.mode = "devboard";
  delivery.handleEvent(projectPayload("merge"));
  mount();
  await tick();
  const toggle = deliveryToggle();

  const previous = connection.send;
  const sent = stubSend();
  try {
    await fireEvent.click(toggle);
    expect(sent.length).toBe(1);
    const save = delivery.pending;
    if (save === null) throw new Error("the activation dispatched no pending save");
    delivery.handleEvent({
      type: "error",
      message: "Unknown delivery mode \"fast-forward\"; use `merge` or `pull-request`.",
      requestId: save.requestId,
    });
    await tick();
    expect(toggle.getAttribute("data-mode")).toBe("merge");
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(toggle.getAttribute("aria-label")).toBe(`Delivery mode: ${DELIVERY_MODE_LABELS.merge}`);
    expect(
      toggle
        .querySelector('[data-testid="delivery-mode-merge-label"]')
        ?.getAttribute("data-active"),
    ).toBe("true");
    expect(
      toggle
        .querySelector('[data-testid="delivery-mode-pull-request-label"]')
        ?.getAttribute("data-active"),
    ).toBe("false");
    expect(
      document.querySelector('[data-testid="delivery-mode-error"]')?.textContent?.trim(),
    ).toContain("Unknown delivery mode");
    expect(document.querySelector('[data-testid="save-feedback"]')).toBeNull();
    expect(saveFeedback.text).toBeNull();

    // The refusal leaves the next activation free to dispatch again.
    await fireEvent.click(toggle);
    const retry = delivery.pending;
    if (retry === null) throw new Error("the retry dispatched no pending save");
    expect(sent).toEqual([
      { type: "setDeliveryMode", mode: "pull-request", requestId: save.requestId },
      { type: "setDeliveryMode", mode: "pull-request", requestId: retry.requestId },
    ]);
    expect(document.querySelector('[data-testid="delivery-mode-error"]')).toBeNull();
  } finally {
    connection.send = previous;
  }
});

test("the delivery switch is disabled on the harness source checkout", async () => {
  layout.mode = "devboard";
  const reason =
    "Delivery mode applies to host projects; this project is the harness source checkout.";
  delivery.handleEvent(projectPayload("merge", "disabled", reason));
  mount();
  await tick();

  const group = document.querySelector('[data-testid="sidebar-delivery-mode"]');
  expect(group).not.toBeNull();
  const toggle = deliveryToggle();
  expect(toggle.hasAttribute("disabled")).toBe(true);
  expect(group?.querySelector('[data-testid="delivery-mode-reason"]')?.textContent?.trim()).toBe(
    reason,
  );
  expect(document.querySelector('[data-testid="delivery-mode-saving"]')).toBeNull();
  expect(document.querySelector('[data-testid="save-feedback"]')).toBeNull();

  // A disabled switch dispatches nothing.
  const previous = connection.send;
  const sent = stubSend();
  try {
    delivery.choose("pull-request");
    await fireEvent.click(toggle);
    expect(sent).toEqual([]);
  } finally {
    connection.send = previous;
  }
});
