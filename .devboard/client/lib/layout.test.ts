import { beforeEach, expect, test } from "bun:test";
import { LAYOUT_KEY, LayoutStore } from "./layout.svelte";

class MemoryStorage {
  private values = new Map<string, string>();

  get length(): number {
    return this.values.size;
  }

  clear(): void {
    this.values.clear();
  }

  getItem(key: string): string | null {
    return this.values.get(key) ?? null;
  }

  key(index: number): string | null {
    return [...this.values.keys()][index] ?? null;
  }

  removeItem(key: string): void {
    this.values.delete(key);
  }

  setItem(key: string, value: string): void {
    this.values.set(key, value);
  }
}

function installStorage(): MemoryStorage {
  const storage = new MemoryStorage();
  Object.defineProperty(globalThis, "localStorage", { value: storage, configurable: true });
  return storage;
}

const MODE_NAMES = ["goal", "issues", "flow", "discover", "devboard"];

beforeEach(() => {
  installStorage();
});

test("a fresh profile starts on Goal with one page in every mode", () => {
  const store = new LayoutStore();

  expect(store.mode).toBe("goal");
  expect(Object.keys(store.tabs).sort()).toEqual([...MODE_NAMES].sort());
  expect(store.activeWorkspaceTab?.title).toBe("Implementation");
  for (const mode of MODE_NAMES) {
    expect(store.tabs[mode as keyof typeof store.tabs]).toHaveLength(1);
    expect(store.activeTab[mode as keyof typeof store.activeTab]).not.toBeNull();
  }
  expect(store.tabs.devboard).toEqual([
    { id: "tools", kind: "mcp-tools", resourceId: "tools", title: "MCP tools" },
  ]);
  expect(store.activeTab.devboard).toBe("tools");
});

test("persists the active Devboard mode and every mode's page", () => {
  const storage = installStorage();
  const store = new LayoutStore();
  store.setMode("devboard");
  store.openTab("goal", { id: "adrs", kind: "adrs", resourceId: "adrs", title: "ADRs" });
  store.persist();

  const stored = JSON.parse(storage.getItem(LAYOUT_KEY) ?? "{}") as {
    mode?: string;
    tabs?: Record<string, unknown[]>;
    activeTab?: Record<string, string | null>;
  };
  expect(stored.mode).toBe("devboard");
  expect(Object.keys(stored.tabs ?? {}).sort()).toEqual([...MODE_NAMES].sort());
  expect(stored.activeTab?.devboard).toBe("tools");
  expect(stored.tabs?.goal).toEqual([
    { id: "adrs", kind: "adrs", resourceId: "adrs", title: "ADRs" },
  ]);
});

test("restores a stored five-mode snapshot", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "devboard",
      theme: "light",
      tabs: {
        goal: [{ id: "adrs", kind: "adrs", resourceId: "adrs", title: "ADRs" }],
        issues: [{ id: "drafts", kind: "drafts", resourceId: "drafts", title: "Draft goals" }],
        flow: [{ id: "history", kind: "history", resourceId: "history", title: "History" }],
        discover: [
          { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" },
        ],
        devboard: [{ id: "tools", kind: "mcp-tools", resourceId: "tools", title: "MCP tools" }],
      },
      activeTab: {
        goal: "adrs",
        issues: "drafts",
        flow: "history",
        discover: "glossary",
        devboard: "tools",
      },
    }),
  );

  const store = new LayoutStore();

  expect(store.mode).toBe("devboard");
  expect(store.theme).toBe("light");
  expect(store.activeWorkspaceTab?.id).toBe("tools");
  expect(store.tabs.goal[0]?.id).toBe("adrs");
  expect(store.tabs.issues[0]?.id).toBe("drafts");
  expect(store.tabs.flow[0]?.id).toBe("history");
  expect(store.tabs.discover[0]?.id).toBe("glossary");
});

test("restores a snapshot written before Devboard existed without losing a mode", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "discover",
      theme: "dark",
      tabs: {
        goal: [{ id: "overview", kind: "overview", resourceId: "overview", title: "Implementation" }],
        issues: [{ id: "agents", kind: "agents", resourceId: "agents", title: "Agents" }],
        flow: [{ id: "overview", kind: "overview", resourceId: "overview", title: "Overview" }],
        discover: [
          {
            id: "testing-strategy",
            kind: "skill",
            resourceId: "discover-testing-strategy",
            title: "Testing strategy",
          },
        ],
      },
      activeTab: {
        goal: "overview",
        issues: "agents",
        flow: "overview",
        discover: "testing-strategy",
      },
    }),
  );

  const store = new LayoutStore();

  expect(store.mode).toBe("discover");
  expect(store.tabs.issues[0]?.id).toBe("agents");
  expect(store.tabs.discover[0]?.id).toBe("testing-strategy");
  // The absent mode keeps its default page rather than a lost mode.
  expect(store.tabs.devboard).toEqual([
    { id: "tools", kind: "mcp-tools", resourceId: "tools", title: "MCP tools" },
  ]);
  expect(store.activeTab.devboard).toBe("tools");
});

test("drops a Background agent page stored in Issues mode", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "issues",
      theme: "dark",
      tabs: {
        issues: [{ id: "scout", kind: "scout", resourceId: "scout", title: "Auto Scout" }],
      },
      activeTab: { issues: "scout" },
    }),
  );

  const store = new LayoutStore();

  expect(store.mode).toBe("issues");
  expect(store.tabs.issues).toEqual([
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
  ]);
  expect(store.activeTab.issues).toBe("overview");
});

test("restores a persisted Complexity page", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "devboard",
      theme: "dark",
      tabs: {
        devboard: [
          {
            id: "complexity",
            kind: "devboard-complexity",
            resourceId: "complexity",
            title: "Complexity",
          },
        ],
      },
      activeTab: { devboard: "complexity" },
    }),
  );

  const store = new LayoutStore();

  expect(store.mode).toBe("devboard");
  expect(store.tabs.devboard).toEqual([
    {
      id: "complexity",
      kind: "devboard-complexity",
      resourceId: "complexity",
      title: "Complexity",
    },
  ]);
  expect(store.activeTab.devboard).toBe("complexity");
});

test("a fresh Flow mode opens on Implementation", () => {
  const store = new LayoutStore();

  expect(store.tabs.flow).toEqual([
    { id: "implementation", kind: "implementation", resourceId: "implementation", title: "Implementation" },
  ]);
  expect(store.activeTab.flow).toBe("implementation");
});

test("an Overview or Steering Flow tab restores as Implementation", () => {
  for (const stored of [
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
    { id: "steering", kind: "steering", resourceId: "steering", title: "Steering" },
  ]) {
    const storage = installStorage();
    storage.setItem(
      LAYOUT_KEY,
      JSON.stringify({
        version: 1,
        mode: "flow",
        theme: "dark",
        tabs: { flow: [stored] },
        activeTab: { flow: stored.id },
      }),
    );

    const store = new LayoutStore();

    expect(store.tabs.flow).toEqual([
      { id: "implementation", kind: "implementation", resourceId: "implementation", title: "Implementation" },
    ]);
    expect(store.activeTab.flow).toBe("implementation");
  }
});

test("a saved Decision board tab restores the board", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "flow",
      theme: "dark",
      tabs: { flow: [{ id: "decisions", kind: "decisions", resourceId: "decisions", title: "Decision board" }] },
      activeTab: { flow: "decisions" },
    }),
  );

  const store = new LayoutStore();

  expect(store.tabs.flow).toEqual([
    { id: "decision-board", kind: "decision-board", resourceId: "decision-board", title: "Decision board" },
  ]);
  expect(store.activeTab.flow).toBe("decision-board");
});

test("a saved widget tab restores as its decision", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "flow",
      theme: "dark",
      tabs: { flow: [{ id: "widget:w1", kind: "widget", resourceId: "w1", title: "One" }] },
      activeTab: { flow: "widget:w1" },
    }),
  );

  const store = new LayoutStore();

  expect(store.tabs.flow).toEqual([
    { id: "decision:w1", kind: "decision", resourceId: "w1", title: "One" },
  ]);
  expect(store.activeTab.flow).toBe("decision:w1");
});

test("a saved conversation tab restores as its decision page", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "flow",
      theme: "dark",
      tabs: {
        flow: [
          { id: "conversation:w1", kind: "conversation", resourceId: "w1", title: "One conversation" },
        ],
      },
      activeTab: { flow: "conversation:w1" },
    }),
  );

  const store = new LayoutStore();

  expect(store.tabs.flow).toEqual([
    { id: "decision:w1", kind: "decision", resourceId: "w1", title: "One" },
  ]);
  expect(store.activeTab.flow).toBe("decision:w1");
});

test("a saved flow-goal tab restores the separate goal page", () => {
  const storage = installStorage();
  storage.setItem(
    LAYOUT_KEY,
    JSON.stringify({
      version: 1,
      mode: "flow",
      theme: "dark",
      tabs: {
        flow: [{ id: "flow-goal", kind: "flow-goal", resourceId: "flow-goal", title: "Flow goal" }],
      },
      activeTab: { flow: "flow-goal" },
    }),
  );

  const store = new LayoutStore();

  expect(store.tabs.flow).toEqual([
    { id: "flow-goal", kind: "flow-goal", resourceId: "flow-goal", title: "Goal" },
  ]);
  expect(store.activeTab.flow).toBe("flow-goal");
});

test("the Issues indicator lands on Overview from another surface", () => {
  const store = new LayoutStore();
  store.openTab("issues", {
    id: "agents",
    kind: "agents",
    resourceId: "agents",
    title: "Agents",
  });
  store.setMode("devboard");

  store.showIssuesOverview();

  expect(store.mode).toBe("issues");
  expect(store.tabs.issues).toEqual([
    { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
  ]);
  expect(store.activeTab.issues).toBe("overview");
});

test("saves each Flow session's collapsed groups and folders with the layout", () => {
  const storage = installStorage();
  const store = new LayoutStore();
  store.toggleFlowMenu("session-a", "group:files");
  store.toggleFlowMenu("session-a", "folder:src/lib");

  const stored = JSON.parse(storage.getItem(LAYOUT_KEY) ?? "{}") as {
    flowMenu?: { sessionId?: string | null; collapsed?: string[] };
  };
  expect(stored.flowMenu).toEqual({
    sessionId: "session-a",
    collapsed: ["group:files", "folder:src/lib"],
  });

  const reloaded = new LayoutStore();
  expect(reloaded.flowMenuCollapsed("session-a", "group:files")).toBe(true);
  expect(reloaded.flowMenuCollapsed("session-a", "folder:src/lib")).toBe(true);
  expect(reloaded.flowMenuCollapsed("session-a", "group:commits")).toBe(false);

  reloaded.toggleFlowMenu("session-a", "group:files");
  expect(reloaded.flowMenuCollapsed("session-a", "group:files")).toBe(false);

  // Another session opens expanded, and its first toggle starts its own state.
  expect(reloaded.flowMenuCollapsed("session-b", "folder:src/lib")).toBe(false);
  reloaded.toggleFlowMenu("session-b", "group:pull-request");
  expect(reloaded.flowMenuCollapsed("session-b", "group:pull-request")).toBe(true);
  expect(reloaded.flowMenuCollapsed("session-a", "folder:src/lib")).toBe(false);
});

test("opens or closes several Flow folders in one saved layout change", () => {
  const storage = installStorage();
  const store = new LayoutStore();
  store.toggleFlowMenu("session-a", "group:files");
  store.toggleFlowMenu("session-a", "folder:docs");

  store.setFlowMenuCollapsed(
    "session-a",
    ["folder:src", "folder:src/lib", "folder:src/lib/deep"],
    true,
  );
  for (const key of [
    "group:files",
    "folder:docs",
    "folder:src",
    "folder:src/lib",
    "folder:src/lib/deep",
  ]) {
    expect(store.flowMenuCollapsed("session-a", key)).toBe(true);
  }

  store.setFlowMenuCollapsed("session-a", ["folder:src", "folder:src/lib"], false);
  expect(store.flowMenuCollapsed("session-a", "folder:src")).toBe(false);
  expect(store.flowMenuCollapsed("session-a", "folder:src/lib")).toBe(false);
  // A key the change does not name keeps its own state.
  expect(store.flowMenuCollapsed("session-a", "folder:src/lib/deep")).toBe(true);
  expect(store.flowMenuCollapsed("session-a", "group:files")).toBe(true);

  const stored = JSON.parse(storage.getItem(LAYOUT_KEY) ?? "{}") as {
    flowMenu?: { sessionId?: string | null; collapsed?: string[] };
  };
  expect(stored.flowMenu).toEqual({
    sessionId: "session-a",
    collapsed: ["group:files", "folder:docs", "folder:src/lib/deep"],
  });

  const reloaded = new LayoutStore();
  expect(reloaded.flowMenuCollapsed("session-a", "folder:src")).toBe(false);
  expect(reloaded.flowMenuCollapsed("session-a", "folder:src/lib/deep")).toBe(true);
  // Another session opens expanded until its own change names a key.
  expect(reloaded.flowMenuCollapsed("session-b", "folder:src")).toBe(false);
  reloaded.setFlowMenuCollapsed("session-b", ["folder:src"], true);
  expect(reloaded.flowMenuCollapsed("session-b", "folder:src")).toBe(true);
});
