import { expect, test } from "bun:test";
import { TABS } from "./codebase-format";
import { buildCommands, type CommandContext } from "./commands";
import { providers } from "./providers.svelte";

/**
 * The fewest store fields `buildCommands` reads at build time: no open pages,
 * no runs, no records. Dynamic rows stay absent, so the assertions cover the
 * static palette plus one row per workspace tab.
 */
const context = {
  goal: {
    goalReady: false,
    revisionDisabled: false,
    next: null,
    runStartDisabled: false,
    lifecycleActive: false,
    lifecycleButtonDisabled: false,
    lifecycle: { paused: false },
    resetDisabled: false,
    resetArmed: false,
    question: null,
    records: [],
    lanes: [],
  },
  goalSkills: {
    prepareDisabled: false,
    skills: [],
  },
  flow: {
    goal: "",
    startDisabled: false,
    stopDisabled: false,
    restoring: false,
    steeringDraft: "",
    prError: null,
    readyDisabled: false,
    mergeDisabled: false,
    conversation: null,
    conclusionDraft: "",
    decisions: [],
    files: [],
    checkpoints: [],
    blockers: [],
    goalCreation: null,
    question: null,
    refusingId: null,
  },
  codebase: {
    hasArtifacts: false,
    startDisabled: false,
    startTitle: null,
    active: false,
    question: null,
    answerDraft: "",
  },
  issues: {
    canStart: false,
    canPause: false,
    canResume: false,
    canStop: false,
    canCheck: false,
    selectedRun: null,
  },
  layout: {
    theme: "dark",
    tabs: { goal: [], issues: [], flow: [], codebase: [], devboard: [] },
    setMode: () => {},
    activateTab: () => {},
  },
  connection: { feedbackEnabled: true, version: null },
  notifications: { live: [], items: [] },
  openTab: () => {},
  closeTab: () => {},
  focusLater: () => {},
  resetLayout: () => {},
  reportIssue: () => {},
  removeElement: () => {},
  redesignElement: () => {},
  cancelReport: () => {},
} as unknown as CommandContext;

test("no two palette commands share a title", () => {
  const titles = buildCommands(context).map((command) => command.title);

  const repeated = titles.filter((title, index) => titles.indexOf(title) !== index);

  expect(repeated).toEqual([]);
});

test("every workspace tab is reachable under a title that names its mode", () => {
  const commands = buildCommands(context);

  const overviews = commands
    .filter((command) => command.title.includes("Overview"))
    .map((command) => [command.id, command.title]);

  expect(overviews).toEqual([
    ["open.issues.overview", "Open Issues: Overview"],
    ["open.flow.overview", "Open Flow: Overview"],
    ["codebase.tab.overview", "Open Codebase: Overview"],
  ]);
});

test("Flow offers exactly the Overview, Decision board, Goal, History, and Pull request pages", () => {
  const ids = new Set(buildCommands(context).map((command) => command.id));

  expect(ids.has("open.flow.overview")).toBe(true);
  expect(ids.has("open.flow.decision-board")).toBe(true);
  expect(ids.has("open.flow.pull-request")).toBe(true);
  expect(ids.has("open.flow.flow-goal")).toBe(true);
  expect(ids.has("open.flow.history")).toBe(true);
  for (const removed of [
    "open.flow.implementation",
    "open.flow.decisions",
    "open.flow.steering",
  ]) {
    expect(ids.has(removed)).toBe(false);
  }
});

test("every Flow page command opens a surface this revision renders", () => {
  const tabs: Array<{ id: string; kind: string; title: string }> = [];
  const recording = {
    ...context,
    openTab: (_mode: string, tab: { id: string; kind: string; title: string }) => tabs.push(tab),
  } as unknown as CommandContext;

  for (const command of buildCommands(recording)) {
    if (command.id.startsWith("open.flow.")) command.run();
  }

  expect(tabs.map((tab) => [tab.id, tab.kind])).toEqual([
    ["overview", "overview"],
    ["decision-board", "decision-board"],
    ["pull-request", "pull-request"],
    ["flow-goal", "flow-goal"],
    ["history", "history"],
  ]);
});

test("Focus Flow steering opens Overview and focuses the inline composer", () => {
  const calls: string[] = [];
  const recording = {
    ...context,
    openTab: (_mode: string, tab: { id: string }) => calls.push(`open ${tab.id}`),
    focusLater: (mode: string, selector: string) => calls.push(`focus ${mode} ${selector}`),
  } as unknown as CommandContext;
  const command = buildCommands(recording).find((entry) => entry.id === "flow.steering.focus");

  command?.run();

  expect(calls).toEqual(["open overview", "focus flow #flow-steering-text"]);
});

test("registers every Codebase page once, keeping the sidebar ids", () => {
  const ids = new Set(buildCommands(context).map((command) => command.id));

  expect(TABS.map((tab) => tab.id).filter((id) => !ids.has(`codebase.tab.${id}`))).toEqual([]);
  expect(ids.has("open.codebase.warnings")).toBe(true);
  expect(
    ["open.codebase.overview", "open.codebase.glossary", "open.codebase.pr-style"].filter((id) =>
      ids.has(id),
    ),
  ).toEqual([]);
});

test("a restoring Flow session disables the steering command despite a typed note", () => {
  const restoring = {
    ...context,
    flow: { ...context.flow, restoring: true, steeringDraft: "Steer left" },
  } as unknown as CommandContext;
  const command = buildCommands(restoring).find((entry) => entry.id === "flow.steering.send");

  expect(command?.disabled?.()).toBe("Wait for the stored Flow session to finish restoring.");
});

test("opening the selected run surfaces Runs before asking for its history", () => {
  const calls: string[] = [];
  const withRun = {
    ...context,
    issues: {
      ...context.issues,
      selectedRun: "run-1",
      openRun: (runId: string) => calls.push(`openRun ${runId}`),
    },
    layout: {
      ...context.layout,
      setMode: (mode: string) => calls.push(`setMode ${mode}`),
    },
    openTab: (mode: string, tab: { id: string }) => calls.push(`openTab ${mode} ${tab.id}`),
  } as unknown as CommandContext;
  const command = buildCommands(withRun).find((entry) => entry.id === "issues.run.open");

  expect(command?.disabled?.()).toBeNull();
  command?.run();

  expect(calls).toEqual(["setMode issues", "openTab issues runs", "openRun run-1"]);
});

test("the run command reports a missing selection", () => {
  const command = buildCommands(context).find((entry) => entry.id === "issues.run.open");

  expect(command?.disabled?.()).toBe("No run is selected.");
});

/**
 * The same minimal context, with every store and callback turned into one
 * counted effect: a field the stub does not model answers a recording no-op, so
 * an unmodelled store method still counts as a real action.
 */
function recordingContext(effect: () => void): CommandContext {
  const store = <T extends object>(base: T): T =>
    new Proxy(base, {
      get: (target, key) => (key in target ? Reflect.get(target, key) : effect),
    }) as T;

  return {
    ...context,
    goal: store({ ...context.goal }),
    goalSkills: store({ ...context.goalSkills }),
    flow: store({ ...context.flow }),
    codebase: store({ ...context.codebase }),
    issues: store({ ...context.issues }),
    goalDrafts: store({}),
    layout: store({ theme: context.layout.theme, tabs: context.layout.tabs }),
    connection: store({ ...context.connection }),
    notifications: store({ live: [], items: [] }),
    openTab: effect,
    closeTab: effect,
    focusLater: effect,
    resetLayout: effect,
    reportIssue: effect,
    removeElement: effect,
    redesignElement: effect,
    cancelReport: effect,
  } as unknown as CommandContext;
}

test("every command the palette offers to run reaches an effect", () => {
  let effects = 0;
  const effect = (): void => {
    effects += 1;
  };
  const openDialog = providers.openDialog;
  providers.openDialog = effect;

  try {
    const idle = buildCommands(recordingContext(effect))
      .filter((command) => command.disabled?.() == null)
      .filter((command) => {
        const before = effects;
        void command.run();
        return effects === before;
      })
      .map((command) => command.id);

    expect(idle).toEqual([]);
  } finally {
    providers.openDialog = openDialog;
  }
});
