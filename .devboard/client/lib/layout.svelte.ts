import type { Mode, Theme } from "./types";
import { agentRegistry } from "../../lib/agent-registry.ts";

export interface WorkspaceTab {
  id: string;
  kind: string;
  resourceId: string;
  title: string;
}

/**
 * The collapsed Flow menu groups and folders of one Flow session. Only the
 * collapsed keys are stored: an absent key is expanded, which is also every
 * group's and folder's state while no layout remembers this session.
 */
export interface FlowMenuState {
  sessionId: string | null;
  collapsed: string[];
}

interface LayoutSnapshot {
  version: 1;
  mode: Mode;
  theme: Theme;
  tabs: Record<Mode, WorkspaceTab[]>;
  activeTab: Record<Mode, string | null>;
  flowMenu: FlowMenuState;
}

export const LAYOUT_KEY = "devboard.layout.v1";

/** The Flow Overview page: the only Flow tab that is not a detail tab. */
export const FLOW_OVERVIEW_TAB: WorkspaceTab = {
  id: "overview",
  kind: "overview",
  resourceId: "overview",
  title: "Overview",
};

/** The read-only decision board and the list of decisions to judge. */
export const FLOW_DECISION_BOARD_TAB: WorkspaceTab = {
  id: "decision-board",
  kind: "decision-board",
  resourceId: "decision-board",
  title: "Decision board",
};

/** The page that owns the goal text, the brief, and the goal interview. */
export const FLOW_GOAL_TAB: WorkspaceTab = {
  id: "flow-goal",
  kind: "flow-goal",
  resourceId: "flow-goal",
  title: "Goal",
};

/** The page that carries the session's pull request details and controls. */
export const FLOW_PULL_REQUEST_TAB: WorkspaceTab = {
  id: "pull-request",
  kind: "pull-request",
  resourceId: "pull-request",
  title: "Pull request",
};

export const THEME_KEY = "devboard.theme";
export const PANE_KEY_PREFIX = "paneforge:";

const MODES: Mode[] = ["goal", "issues", "flow", "discover", "devboard"];

function defaultTab(mode: Mode): WorkspaceTab {
  if (mode === "devboard") {
    return { id: "tools", kind: "mcp-tools", resourceId: "tools", title: "MCP tools" };
  }
  if (mode === "flow") return { ...FLOW_OVERVIEW_TAB };
  return {
    id: "overview",
    kind: "overview",
    resourceId: "overview",
    title: mode === "goal" ? "Implementation" : "Overview",
  };
}

export function defaultTabs(): Record<Mode, WorkspaceTab[]> {
  return {
    goal: [defaultTab("goal")],
    issues: [defaultTab("issues")],
    flow: [defaultTab("flow")],
    discover: [defaultTab("discover")],
    devboard: [defaultTab("devboard")],
  };
}

function defaultActive(): Record<Mode, string | null> {
  return {
    goal: "overview",
    issues: "overview",
    flow: FLOW_OVERVIEW_TAB.id,
    discover: "overview",
    devboard: "tools",
  };
}

function isMode(value: unknown): value is Mode {
  return (
    value === "goal" ||
    value === "issues" ||
    value === "flow" ||
    value === "discover" ||
    value === "devboard"
  );
}

function validTab(value: unknown): value is WorkspaceTab {
  if (typeof value !== "object" || value === null) return false;
  const tab = value as Record<string, unknown>;
  return (
    typeof tab.id === "string" &&
    typeof tab.kind === "string" &&
    typeof tab.resourceId === "string" &&
    typeof tab.title === "string"
  );
}

/** A tab a previous revision could persist but this one no longer renders. */
function normalizeTab(mode: Mode, tab: WorkspaceTab): WorkspaceTab {
  if (mode === "flow" && tab.id === "flow-goal") return { ...FLOW_GOAL_TAB };
  // The decision conversation renders inline on its decision page, so a saved
  // conversation tab restores as that decision's tab instead of an empty page.
  if (mode === "flow" && (tab.kind === "conversation" || tab.id.startsWith("conversation:"))) {
    const decisionId =
      tab.resourceId.length > 0 ? tab.resourceId : tab.id.replace(/^conversation:/, "");
    const suffix = " conversation";
    return {
      id: `decision:${decisionId}`,
      kind: "decision",
      resourceId: decisionId,
      title: tab.title.endsWith(suffix) ? tab.title.slice(0, -suffix.length) : tab.title,
    };
  }
  // The goal surface moved out of the old Overview, and Steering became a
  // section of the one Implementation page. A saved Decision board tab opens
  // the board again, and a saved widget tab becomes its decision.
  if (mode === "flow" && (tab.id === "decisions" || tab.kind === "decisions")) {
    return { ...FLOW_DECISION_BOARD_TAB };
  }
  if (mode === "flow" && (tab.kind === "widget" || tab.id.startsWith("widget:"))) {
    return {
      ...tab,
      id: tab.id.replace(/^widget:/, "decision:"),
      kind: "decision",
    };
  }
  if (
    mode === "flow" &&
    (tab.id === "implementation" ||
      tab.kind === "implementation" ||
      tab.id === "overview" ||
      tab.kind === "overview" ||
      tab.id === "steering" ||
      tab.kind === "steering")
  ) {
    return { ...FLOW_OVERVIEW_TAB };
  }
  if (mode === "issues" && agentRegistry.get(tab.kind) !== undefined) {
    return defaultTab("issues");
  }
  if (mode === "issues" && tab.kind === "issues") {
    return { ...tab, kind: "queue", id: "issues" };
  }
  if (mode === "discover" && tab.kind === "term") {
    return { id: "glossary", kind: "glossary", resourceId: "glossary", title: "Glossary" };
  }
  if (mode === "goal" && tab.id === "overview") return { ...tab, title: "Implementation" };
  return tab;
}

function defaultFlowMenu(): FlowMenuState {
  return { sessionId: null, collapsed: [] };
}

function readFlowMenu(value: unknown): FlowMenuState {
  if (typeof value !== "object" || value === null) return defaultFlowMenu();
  const record = value as Record<string, unknown>;
  return {
    sessionId: typeof record.sessionId === "string" ? record.sessionId : null,
    collapsed: Array.isArray(record.collapsed)
      ? record.collapsed.filter((key): key is string => typeof key === "string")
      : [],
  };
}

function readSnapshot(): LayoutSnapshot | null {
  try {
    const raw = localStorage.getItem(LAYOUT_KEY);
    if (raw === null) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return null;
    const snapshot = parsed as Record<string, unknown>;
    if (!isMode(snapshot.mode)) return null;
    const tabs = snapshot.tabs as Record<string, unknown> | undefined;
    const active = snapshot.activeTab as Record<string, unknown> | undefined;
    if (tabs === undefined || active === undefined) return null;
    const nextTabs = defaultTabs();
    const nextActive = defaultActive();
    for (const mode of MODES) {
      const list = tabs[mode];
      if (Array.isArray(list)) {
        const clean = list.filter(validTab);
        const id = active[mode];
        const chosen = clean.find((tab) => tab.id === id) ?? clean[0];
        if (chosen !== undefined) {
          const restored = normalizeTab(mode, chosen);
          nextTabs[mode] = [restored];
          nextActive[mode] = restored.id;
        }
      }
    }
    const theme: Theme = snapshot.theme === "light" ? "light" : "dark";
    return {
      version: 1,
      mode: snapshot.mode,
      theme,
      tabs: nextTabs,
      activeTab: nextActive,
      flowMenu: readFlowMenu(snapshot.flowMenu),
    };
  } catch {
    return null;
  }
}

export class LayoutStore {
  mode = $state<Mode>("goal");
  theme = $state<Theme>("dark");
  tabs = $state<Record<Mode, WorkspaceTab[]>>(defaultTabs());
  activeTab = $state<Record<Mode, string | null>>(defaultActive());
  /** The collapsed Flow menu groups and folders; expanded is the default. */
  flowMenu = $state<FlowMenuState>(defaultFlowMenu());
  /** Bumping the epoch remounts PaneForge groups so stored split sizes are gone. */
  epoch = $state(0);

  constructor() {
    const snapshot = readSnapshot();
    if (snapshot !== null) {
      this.mode = snapshot.mode;
      this.theme = snapshot.theme;
      this.tabs = snapshot.tabs;
      this.activeTab = snapshot.activeTab;
      this.flowMenu = snapshot.flowMenu;
    } else {
      try {
        const stored = localStorage.getItem(THEME_KEY);
        if (stored === "light" || stored === "dark") this.theme = stored;
      } catch {
        // A blocked localStorage leaves the dark default.
      }
    }
  }

  get activeWorkspaceTab(): WorkspaceTab | null {
    const id = this.activeTab[this.mode];
    return this.tabs[this.mode].find((tab) => tab.id === id) ?? null;
  }

  tab(mode: Mode, id: string): WorkspaceTab | null {
    return this.tabs[mode].find((tab) => tab.id === id) ?? null;
  }

  /**
   * Whether one group or folder is collapsed for this Flow session. State
   * saved for another session never applies: that session opens expanded.
   */
  flowMenuCollapsed(sessionId: string | null, key: string): boolean {
    return this.flowMenu.sessionId === sessionId && this.flowMenu.collapsed.includes(key);
  }

  /** Toggles one group or folder and saves the layout for this session. */
  toggleFlowMenu(sessionId: string | null, key: string): void {
    const collapsed =
      this.flowMenu.sessionId === sessionId ? this.flowMenu.collapsed : [];
    this.flowMenu = {
      sessionId,
      collapsed: collapsed.includes(key)
        ? collapsed.filter((entry) => entry !== key)
        : [...collapsed, key],
    };
    this.persist();
  }

  /**
   * Opens or closes several groups and folders at once and saves the layout
   * for this session. Named keys take the requested state; every other saved
   * key keeps its own.
   */
  setFlowMenuCollapsed(
    sessionId: string | null,
    keys: readonly string[],
    collapsed: boolean,
  ): void {
    const current =
      this.flowMenu.sessionId === sessionId ? this.flowMenu.collapsed : [];
    const kept = current.filter((entry) => !keys.includes(entry));
    this.flowMenu = {
      sessionId,
      collapsed: collapsed
        ? [...kept, ...keys.filter((key) => !current.includes(key))]
        : kept,
    };
    this.persist();
  }

  setMode(mode: Mode): void {
    this.mode = mode;
  }

  /**
   * The status-bar indicator reports issue automation state, so activating it
   * lands on the Overview instead of whichever Issues surface was open before.
   */
  showIssuesOverview(): void {
    this.setMode("issues");
    this.openTab("issues", defaultTab("issues"));
  }

  setTheme(theme: Theme): void {
    this.theme = theme;
    applyTheme(theme);
    try {
      localStorage.setItem(THEME_KEY, theme);
    } catch {
      // The theme still applies for this session.
    }
  }

  toggleTheme(): void {
    this.setTheme(this.theme === "dark" ? "light" : "dark");
  }

  /** One surface per mode: opening a tab replaces the visible page. */
  openTab(mode: Mode, tab: WorkspaceTab, activate = true): void {
    this.tabs[mode] = [tab];
    if (activate) this.activeTab[mode] = tab.id;
  }

  activateTab(mode: Mode, id: string): void {
    if (!this.tabs[mode].some((tab) => tab.id === id)) return;
    this.activeTab[mode] = id;
  }

  /** Removes a tab and returns the new active id so callers can move focus. */
  closeTab(mode: Mode, id: string): string | null {
    const list = this.tabs[mode];
    const index = list.findIndex((tab) => tab.id === id);
    if (index < 0) return this.activeTab[mode];
    const remaining = list.filter((tab) => tab.id !== id);
    this.tabs[mode] = remaining;
    if (this.activeTab[mode] === id) {
      const next = remaining[Math.min(index, remaining.length - 1)] ?? null;
      this.activeTab[mode] = next?.id ?? null;
    }
    return this.activeTab[mode];
  }

  reset(): void {
    try {
      for (const key of Object.keys(localStorage)) {
        if (key.startsWith(PANE_KEY_PREFIX)) localStorage.removeItem(key);
      }
      localStorage.removeItem(LAYOUT_KEY);
    } catch {
      // Reset still resets the in-memory layout.
    }
    this.mode = "goal";
    this.tabs = defaultTabs();
    this.activeTab = defaultActive();
    this.flowMenu = defaultFlowMenu();
    this.setTheme("dark");
    this.epoch += 1;
  }

  serialize(): LayoutSnapshot {
    return {
      version: 1,
      mode: this.mode,
      theme: this.theme,
      tabs: this.tabs,
      activeTab: this.activeTab,
      flowMenu: this.flowMenu,
    };
  }

  persist(): void {
    try {
      localStorage.setItem(LAYOUT_KEY, JSON.stringify(this.serialize()));
    } catch {
      // Layout persistence is best effort; the session keeps working.
    }
  }
}

export function applyTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
  document.documentElement.style.colorScheme = theme;
}

export const layout = new LayoutStore();
