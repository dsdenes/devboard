import { afterEach, expect, jest, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { SKILL_TABS } from "../codebase-format";
import type { CodebaseStatePayload } from "../types";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the component and
// the testing library load after registration.
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: CodebaseOverview } = await import("./CodebaseOverview.svelte");
const { default: CodebaseWorkspace } = await import("./CodebaseWorkspace.svelte");
const { codebase } = await import("../codebase.svelte");
const { connection } = await import("../connection.svelte");
const { layout } = await import("../layout.svelte");

afterEach(() => {
  cleanup();
  codebase.state = null;
  codebase.active = false;
  codebase.starting = false;
  codebase.runningAll = false;
  codebase.remoteUrl = "";
  codebase.error = null;
  codebase.errorAgent = null;
});

function leaf(value: unknown): Record<string, unknown> {
  return { value, evidence: ["."], confidence: "observed" };
}

function sheet(): Record<string, unknown> {
  return {
    schemaVersion: 1,
    definition: leaf("A fixture host that places orders."),
    stack: leaf(["TypeScript", "Bun"]),
    commands: {
      test: leaf("bun test"),
      build: leaf("bun run build"),
    },
    testing: {
      levels: leaf([
        { level: "unit", tests: "1", happyPath: "1", paths: ["test"], command: "bun test", fixtures: [] },
      ]),
    },
    architecture: {
      contexts: leaf([
        {
          name: "Checkout",
          path: "src/checkout",
          responsibility: "Places the order.",
          entryPoints: ["src/checkout/flow.ts"],
        },
        { name: "Orders", path: "src", responsibility: "Owns records.", entryPoints: ["src"] },
      ]),
      dependencyDirection: leaf("Checkout depends on Orders."),
      externalBoundaries: leaf(["PostgreSQL"]),
      sharedKernels: leaf(["src/shared"]),
    },
    runtime: {
      languages: leaf(["TypeScript"]),
      manifests: leaf(["package.json"]),
    },
  };
}

function state(overviewLinks: Record<string, string>): CodebaseStatePayload {
  return {
    active: false,
    runId: null,
    startedAt: null,
    activeAgent: null,
    runningAll: false,
    agents: [],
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
    manifest: null,
    freshness: null,
    sheet: sheet(),
    dependencyRepositories: { TypeScript: "https://github.com/microsoft/TypeScript" },
    overviewLinks,
    prStyle: null,
    prKnowledge: null,
    glossaries: [],
    glossaryUsage: {},
    glossarySignificance: {},
    decisions: [],
    skills: [],
  };
}

const FILE = "vscode://file//host/src/checkout/flow.ts";
const DIRECTORY = "vscode://file//host/src";
const MANIFEST = "vscode://file//host/package.json";

function anchor(container: HTMLElement, text: string): HTMLAnchorElement | null {
  return (
    [...container.querySelectorAll("a")].find(
      (candidate) => candidate.textContent?.trim() === text,
    ) ?? null
  );
}

function chip(container: HTMLElement, text: string): Element | null {
  return (
    [...container.querySelectorAll(".code-chip")].find(
      (candidate) => candidate.textContent?.trim() === text,
    ) ?? null
  );
}

test("an existing file, directory, and manifest render as VS Code anchors", () => {
  codebase.state = state({
    "src/checkout/flow.ts": FILE,
    src: DIRECTORY,
    "package.json": MANIFEST,
  });
  const view = render(CodebaseOverview);

  expect(anchor(view.container, "src/checkout/flow.ts")?.getAttribute("href")).toBe(FILE);
  expect(anchor(view.container, "src")?.getAttribute("href")).toBe(DIRECTORY);
  expect(anchor(view.container, "package.json")?.getAttribute("href")).toBe(MANIFEST);
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(3);
});

test("a missing path, a command, and a boundary stay plain", () => {
  codebase.state = state({
    "src/checkout/flow.ts": FILE,
    src: DIRECTORY,
    "package.json": MANIFEST,
  });
  const view = render(CodebaseOverview);

  const kernel = chip(view.container, "src/shared");
  expect(kernel?.tagName).toBe("CODE");
  expect(kernel?.hasAttribute("href")).toBe(false);
  expect(anchor(view.container, "PostgreSQL")).toBeNull();
  expect(anchor(view.container, "bun test")).toBeNull();
  expect(anchor(view.container, "Checkout depends on Orders.")).toBeNull();
});

test("a stack chip keeps its repository link and target", () => {
  codebase.state = state({});
  const view = render(CodebaseOverview);
  const stack = anchor(view.container, "TypeScript");

  expect(stack?.getAttribute("href")).toBe("https://github.com/microsoft/TypeScript");
  expect(stack?.getAttribute("target")).toBe("_blank");
});

function stackValue(value: unknown): void {
  (codebase.state!.sheet as Record<string, unknown>).stack = leaf(value);
}

function stackSubtitle(container: HTMLElement): string {
  const subtitle = container.querySelector('[data-field="stack"] .panel__subtitle');
  return subtitle?.textContent?.trim().replace(/\s+/g, " ") ?? "";
}

test("an observed empty stack renders no Stack card and no sentinel chip", () => {
  codebase.state = state({});
  stackValue([]);
  const view = render(CodebaseOverview);

  expect(card(view.container, "stack")).toBeNull();
  expect(chip(view.container, "None detected.")).toBeNull();
  expect(view.container.textContent).not.toContain("1 entries");
});

test("a stack whose only entry is the sentinel renders no Stack card", () => {
  codebase.state = state({});
  stackValue(["None detected."]);
  const view = render(CodebaseOverview);

  expect(card(view.container, "stack")).toBeNull();
  expect(chip(view.container, "None detected.")).toBeNull();
});

test("a one-entry stack counts one entry and renders one chip", () => {
  codebase.state = state({});
  stackValue(["Redis 7"]);
  const view = render(CodebaseOverview);
  const stack = card(view.container, "stack");

  expect(stackSubtitle(view.container)).toBe("1 entry");
  expect(stack?.querySelectorAll(".code-chip")).toHaveLength(1);
  expect(chip(view.container, "Redis")).not.toBeNull();
});

test("a three-entry stack counts three entries and one chip each", () => {
  codebase.state = state({});
  stackValue(["TypeScript", "Bun", "Vite"]);
  const view = render(CodebaseOverview);
  const stack = card(view.container, "stack");

  expect(stackSubtitle(view.container)).toBe("3 entries");
  expect(stack?.querySelectorAll(".code-chip")).toHaveLength(3);
});

test("an absolute or escaping value stays plain text", () => {
  codebase.state = state({});
  const payload = codebase.state as CodebaseStatePayload;
  const architecture = payload.sheet?.architecture as {
    contexts: { value: Array<Record<string, unknown>> };
  };
  const escapees = ["/etc/passwd", "../outside.ts", "src/../../escape.ts"];
  architecture.contexts.value[0]!.entryPoints = escapees;
  const view = render(CodebaseOverview);

  for (const text of escapees) {
    expect(chip(view.container, text)?.tagName).toBe("CODE");
  }
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

// The server publishes `overviewLinks` for a host target alone, so a payload
// without the map is the whole client-side contract: every chip stays plain.
test("a payload without overviewLinks keeps every chip plain", () => {
  codebase.state = state({});
  const view = render(CodebaseOverview);

  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
  expect(chip(view.container, "src/checkout/flow.ts")?.tagName).toBe("CODE");
  expect(chip(view.container, "src")?.tagName).toBe("CODE");
  expect(anchor(view.container, "package.json")).toBeNull();
  expect(view.container.textContent).toContain("package.json");
});

test("an in-flight clone keeps the active row and names the clone", () => {
  const retained = "https://github.com/acme/retained";
  const fresh = "https://github.com/acme/fresh";
  codebase.state = {
    ...state({}),
    remoteAvailable: true,
    retained: [
      { url: retained, owner: "acme", repo: "retained", completedAt: "2026-05-01T00:00:00.000Z" },
    ],
    target: { kind: "remote", url: retained, owner: "acme", repo: "retained", checkout: false },
    cloning: { url: fresh },
    repository: "acme/fresh",
  };
  const view = renderWorkspace();

  const rows = view.container.querySelectorAll('.codebase-remote__item[data-active="true"]');
  expect(rows).toHaveLength(1);
  expect(rows[0]?.textContent).toContain(retained);
  const active = rows[0]?.querySelector('[data-testid="codebase-remote-switch"]');
  expect(active?.getAttribute("data-url")).toBe(retained);
  expect(active?.getAttribute("aria-current")).toBe("true");
  expect(view.container.querySelector('[data-testid="codebase-remote-clear"]')).not.toBeNull();
  expect(view.container.querySelector('[data-testid="codebase-remote-cloning"]')?.textContent).toContain(
    fresh,
  );
  // The header keeps naming the project being discovered.
  const title = view.container.querySelector("h1");
  expect(title?.textContent?.trim()).toBe("acme/fresh");
  expect(title?.getAttribute("title")).toBe(fresh);
});

test("a served checkout with saved targets names itself in one active row", () => {
  codebase.state = { ...remoteState(), target: { kind: "host" }, repository: "acme/host" };
  const view = renderWorkspace();
  const strip = view.container.querySelector('[data-testid="codebase-scope"]');

  // The served row states the scope, so no line above the list repeats it.
  expect(strip?.querySelector('[data-testid="codebase-scope-name"]')).toBeNull();
  const active = strip?.querySelectorAll('.codebase-remote__item[data-active="true"]') ?? [];
  expect(active).toHaveLength(1);
  expect(active[0]?.textContent).toContain("Served checkout");
  expect(active[0]?.textContent).toContain("acme/host");
  expect(active[0]?.querySelector('[data-testid="codebase-remote-clear"]')).not.toBeNull();
  expect(strip?.querySelectorAll('.badge[data-tone="accent"]')).toHaveLength(1);
});

function card(container: HTMLElement, field: string): HTMLElement | null {
  return container.querySelector(`[data-field="${field}"]`);
}

function architectureSection(): Record<string, unknown> {
  return (codebase.state!.sheet as Record<string, unknown>).architecture as Record<string, unknown>;
}

test("an unknown shared-kernels leaf renders its reason instead of the empty line", () => {
  codebase.state = state({});
  architectureSection().sharedKernels = {
    value: null,
    evidence: ["."],
    confidence: "unknown",
    reason: "The crawl could not read the workspace layout.",
  };
  const view = render(CodebaseOverview);
  const kernels = card(view.container, "shared-kernels");
  const text = kernels?.textContent?.replace(/\s+/g, " ").trim() ?? "";

  expect(kernels).not.toBeNull();
  expect(text).toContain("unknown — The crawl could not read the workspace layout.");
  expect(text).not.toContain("No shared kernel was detected.");
  expect(kernels?.querySelector('[data-testid="codebase-shared-kernels"]')).toBeNull();
});

test("an observed empty shared-kernels leaf renders the empty line", () => {
  codebase.state = state({});
  architectureSection().sharedKernels = leaf([]);
  const view = render(CodebaseOverview);
  const kernels = card(view.container, "shared-kernels");

  expect(kernels?.textContent).toContain("No shared kernel was detected.");
  expect(kernels?.querySelector(".panel__subtitle")).toBeNull();
  expect(kernels?.querySelector('[data-testid="codebase-shared-kernels"]')).toBeNull();
});

test("one shared kernel links to VS Code and counts one kernel", () => {
  codebase.state = state({ "src/shared": DIRECTORY });
  const view = render(CodebaseOverview);
  const kernels = card(view.container, "shared-kernels");
  const link = kernels === null ? null : anchor(kernels, "src/shared");

  expect(link?.getAttribute("href")).toBe(DIRECTORY);
  expect(link?.getAttribute("title")).toBe("Open in VS Code");
  expect(
    kernels?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("1 kernel");
});

test("two shared kernels stay plain and count two kernels", () => {
  codebase.state = state({});
  architectureSection().sharedKernels = leaf(["src/shared", "src/orders"]);
  const view = render(CodebaseOverview);
  const kernels = card(view.container, "shared-kernels");

  expect(
    kernels?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("2 kernels");
  expect(kernels === null ? null : chip(kernels, "src/shared")?.tagName).toBe("CODE");
  expect(kernels === null ? null : chip(kernels, "src/orders")?.tagName).toBe("CODE");
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

test("a missing shared-kernels leaf drops only that card", () => {
  codebase.state = state({});
  delete architectureSection().sharedKernels;
  const view = render(CodebaseOverview);

  expect(card(view.container, "shared-kernels")).toBeNull();
  expect(card(view.container, "external-boundaries")).not.toBeNull();
  expect(chip(view.container, "PostgreSQL")).not.toBeNull();
});

test("two external boundaries render one plain chip each and count two systems", () => {
  codebase.state = state({});
  architectureSection().externalBoundaries = leaf(["PostgreSQL", "Stripe"]);
  const view = render(CodebaseOverview);
  const boundaries = card(view.container, "external-boundaries");

  expect(boundaries?.querySelectorAll(".code-chip")).toHaveLength(2);
  expect(
    boundaries?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("2 systems");
  expect(boundaries?.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

function contextsValue(value: Array<Record<string, unknown>>): void {
  const payload = codebase.state as CodebaseStatePayload;
  const architecture = payload.sheet?.architecture as {
    contexts: { value: Array<Record<string, unknown>> };
  };
  architecture.contexts.value = value;
}

test("a context record with only a path renders no row and no count", () => {
  codebase.state = state({});
  contextsValue([{ name: "", path: "src/orders" }]);
  const view = render(CodebaseOverview);

  expect(view.container.querySelectorAll("li.codebase-context")).toHaveLength(0);
  expect(view.container.querySelector('[data-testid="codebase-contexts"]')).toBeNull();
  const counts = [...view.container.querySelectorAll(".panel__subtitle")].map((element) =>
    element.textContent?.trim().replace(/\s+/g, " ") ?? "",
  );
  expect(counts.some((text) => /^\d+ contexts?$/.test(text))).toBe(false);
});

test("a named context without a path still renders its row", () => {
  codebase.state = state({});
  contextsValue([{ name: "Orders", responsibility: "Owns records." }]);
  const view = render(CodebaseOverview);

  const row = view.container.querySelector("li.codebase-context");
  expect(row?.getAttribute("data-context")).toBe("Orders");
  expect(row?.textContent).toContain("Owns records.");
});

test("a context's path renders no chip while its entry points do", () => {
  codebase.state = state({ "src/checkout": DIRECTORY, "src/checkout/flow.ts": FILE });
  const view = render(CodebaseOverview);
  const row = view.container.querySelector('li.codebase-context[data-context="Checkout"]');
  const texts = [...(row?.querySelectorAll(".code-chip") ?? [])].map(
    (element) => element.textContent?.trim() ?? "",
  );

  expect(texts).toEqual(["src/checkout/flow.ts"]);
  expect(anchor(view.container, "src/checkout/flow.ts")?.getAttribute("href")).toBe(FILE);
  expect(anchor(view.container, "src/checkout")).toBeNull();
});

test("a dependency direction renders no row", () => {
  codebase.state = state({});
  const view = render(CodebaseOverview);

  expect(view.container.textContent).not.toContain("Checkout depends on Orders.");
});

function commandsValue(value: Record<string, unknown>): void {
  (codebase.state!.sheet as Record<string, unknown>).commands = value;
}

function coverageText(container: HTMLElement): string {
  return (
    container
      .querySelector('[data-testid="codebase-command-coverage"]')
      ?.textContent?.trim()
      .replace(/\s+/g, " ") ?? ""
  );
}

test("a try-out that aliases the suite counts one slot and lists one row", async () => {
  codebase.state = state({});
  commandsValue({
    test: leaf("bun test"),
    tryOut: leaf("bun test"),
    build: leaf("bun run build"),
  });
  const view = render(CodebaseOverview);
  const rows = (): number =>
    view.container.querySelectorAll('[data-testid="codebase-command-list"] tbody tr').length;

  expect(coverageText(view.container)).toBe("2 of 7 found");
  expect(rows()).toBe(2);

  await fireEvent.click(view.container.querySelector('[data-testid="codebase-command-coverage"]')!);

  expect(coverageText(view.container)).toBe("2 of 7 found");
  expect(rows()).toBe(7);
});

test("a sheet that records no command reads zero of every slot", () => {
  codebase.state = state({});
  commandsValue({});
  const view = render(CodebaseOverview);

  expect(coverageText(view.container)).toBe("0 of 8 found");
});

function testingLevels(value: unknown, confidence: string): void {
  const testing = (codebase.state!.sheet as Record<string, unknown>).testing as Record<
    string,
    unknown
  >;
  testing.levels = {
    value,
    evidence: [],
    confidence,
    reason: "No test files were found in the crawled files.",
  };
}

test("an unknown levels leaf renders its reason with no zero count", () => {
  codebase.state = state({});
  testingLevels(null, "unknown");
  const view = render(CodebaseOverview);
  const testing = card(view.container, "testing");
  const text = testing?.textContent?.replace(/\s+/g, " ") ?? "";

  expect(testing?.querySelector(".panel__subtitle")).toBeNull();
  expect(text).not.toContain("0 levels");
  expect(text).not.toContain("0 tests");
  expect(text).toContain("No test files were found in the crawled files.");
});

test("an observed levels leaf counts its level and its test in the subtitle", () => {
  codebase.state = state({});
  const view = render(CodebaseOverview);
  const subtitle = card(view.container, "testing")?.querySelector(".panel__subtitle");

  expect(subtitle?.textContent?.trim().replace(/\s+/g, " ")).toBe("1 level · 1 test");
});

function remoteState(): CodebaseStatePayload {
  const payload = state({});
  payload.remoteAvailable = true;
  payload.retained = [
    {
      url: "https://github.com/acme/retained",
      owner: "acme",
      repo: "retained",
      completedAt: "2026-01-01T00:00:00.000Z",
    },
  ];
  payload.target = {
    kind: "remote",
    url: "https://github.com/acme/retained",
    owner: "acme",
    repo: "retained",
    checkout: false,
  };
  return payload;
}

/** The scope strip sits at the top of the workspace, above every page. */
function renderWorkspace() {
  layout.mode = "codebase";
  return render(CodebaseWorkspace, {
    tab: { id: "overview", kind: "overview", resourceId: "overview", title: "Overview" },
  });
}

// An aria-label outranks an associated <label>, so the name a browser computes
// is the aria-label when one is present and the label text otherwise.
function labelText(container: Element, id: string): string {
  return container.querySelector(`label[for="${id}"]`)?.textContent?.trim() ?? "";
}

function exposedName(container: Element, control: Element | null): string {
  if (control === null) return "";
  const explicit = control.getAttribute("aria-label");
  if (explicit !== null) return explicit.trim();
  return labelText(container, control.id);
}

test("the scope strip names its field, its scope, and each row's action", () => {
  codebase.state = remoteState();
  const view = renderWorkspace();

  const input = view.container.querySelector('[data-testid="codebase-remote-url"]');
  expect(labelText(view.container, "codebase-remote-url")).toBe("GitHub repository URL");
  expect(exposedName(view.container, input)).toBe("GitHub repository URL");
  expect(exposedName(view.container, input)).toBe(labelText(view.container, "codebase-remote-url"));

  const row = view.container.querySelector('[data-testid="codebase-remote-switch"]');
  const url = row?.getAttribute("data-url") ?? "";
  expect(row?.textContent?.trim()).toBe(url);
  // The accessible name states the action and contains the visible row text,
  // so voice control can say what the row shows.
  expect(exposedName(view.container, row)).toBe(`Switch to ${url}`);
  expect(exposedName(view.container, row)).toContain(row?.textContent?.trim() ?? "");
  expect(row?.getAttribute("aria-current")).toBe("true");

  const served = view.container.querySelector('[data-testid="codebase-remote-clear"]');
  expect(served?.textContent).toContain("Served checkout");
  expect(exposedName(view.container, served)).toContain("served checkout");

  const panel = view.container.querySelector('[data-testid="codebase-scope"]');
  expect(exposedName(view.container, panel)).toBe("Codebase scope");
  expect(exposedName(view.container, panel)).toBe(
    panel?.querySelector("h2")?.textContent?.trim() ?? "",
  );
});

test("the URL field shows the active target after a reload", () => {
  codebase.handleEvent({ type: "codebaseState", state: remoteState() });
  const view = renderWorkspace();

  const input = view.container.querySelector('[data-testid="codebase-remote-url"]');
  expect(input?.getAttribute("value") ?? (input as HTMLInputElement | null)?.value).toBe(
    "https://github.com/acme/retained",
  );
});

test("Run all disables the remote strip's switch, remove, and clear", () => {
  const previous = connection.state;
  connection.state = "open";
  try {
    codebase.state = remoteState();
    codebase.active = false;
    codebase.starting = false;
    codebase.runningAll = true;
    const view = renderWorkspace();

    for (const testid of [
      "codebase-remote-switch",
      "codebase-remote-remove",
      "codebase-remote-clear",
    ]) {
      const control = view.container.querySelector(`[data-testid="${testid}"]`);
      expect(control).not.toBeNull();
      expect(control?.hasAttribute("disabled")).toBe(true);
      expect(control?.getAttribute("title")).toBe("Run all is running");
    }
  } finally {
    connection.state = previous;
  }
});

const SECOND = "https://github.com/acme/second";

/** Two retained projects, the first one active, so a switch has a real target. */
function twoRetainedRemoteState(): CodebaseStatePayload {
  const payload = remoteState();
  payload.retained = [
    ...payload.retained,
    { url: SECOND, owner: "acme", repo: "second", completedAt: "2026-01-02T00:00:00.000Z" },
  ];
  return payload;
}

/** An open socket that keeps every frame a rendered control dispatches. */
function recordSends(): { sent: unknown[]; restore: () => void } {
  const previousSend = connection.send;
  const previousState = connection.state;
  const sent: unknown[] = [];
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  connection.state = "open";
  return {
    sent,
    restore: () => {
      connection.send = previousSend;
      connection.state = previousState;
    },
  };
}

test("choosing another saved target sends one switch frame with that URL", async () => {
  const sends = recordSends();
  try {
    codebase.state = twoRetainedRemoteState();
    const view = renderWorkspace();
    const rows = [
      ...view.container.querySelectorAll('[data-testid="codebase-remote-switch"]'),
    ];
    expect(rows.map((row) => row.getAttribute("data-url"))).toEqual([
      "https://github.com/acme/retained",
      SECOND,
    ]);

    await fireEvent.click(rows[1]!);
    await tick();

    expect(sends.sent).toEqual([{ type: "switchCodebaseRemote", url: SECOND }]);
  } finally {
    sends.restore();
  }
});

test("one row's Remove sends one frame naming that row's URL alone", async () => {
  const sends = recordSends();
  try {
    codebase.state = twoRetainedRemoteState();
    const view = renderWorkspace();
    const buttons = [
      ...view.container.querySelectorAll('[data-testid="codebase-remote-remove"]'),
    ];
    expect(buttons.map((button) => button.getAttribute("data-url"))).toEqual([
      "https://github.com/acme/retained",
      SECOND,
    ]);

    await fireEvent.click(buttons[1]!);
    await tick();

    expect(sends.sent).toEqual([{ type: "removeCodebaseRemote", url: SECOND }]);
  } finally {
    sends.restore();
  }
});

test("the strip's Clear sends one clear frame", async () => {
  const sends = recordSends();
  try {
    codebase.state = remoteState();
    codebase.remoteUrl = "https://github.com/acme/draft";
    const view = renderWorkspace();

    await fireEvent.click(
      view.container.querySelector('[data-testid="codebase-remote-clear"]')!,
    );
    await tick();

    expect(sends.sent).toEqual([{ type: "clearCodebaseRemote" }]);
    expect(codebase.remoteUrl).toBe("");
  } finally {
    sends.restore();
  }
});

test("a refused remote submission keeps the typed URL and never claims no answer", async () => {
  const previousSend = connection.send;
  const previousState = connection.state;
  const sent: unknown[] = [];
  connection.send = ((command: unknown) => {
    sent.push(command);
    return true;
  }) as typeof connection.send;
  connection.state = "open";
  jest.useFakeTimers();
  try {
    codebase.state = remoteState();
    const view = renderWorkspace();
    const refused = "http://github.com/octocat/Hello-World";
    const input = view.container.querySelector(
      '[data-testid="codebase-remote-url"]',
    ) as HTMLInputElement;

    await fireEvent.input(input, { target: { value: refused } });
    await fireEvent.click(
      view.container.querySelector('[data-testid="codebase-remote-start"]')!,
    );
    await tick();

    expect(sent).toEqual([{ type: "saveCodebaseRemote", url: refused }]);
    expect(input.value).toBe(refused);

    codebase.handleEvent({
      type: "codebaseError",
      message: "Could not save the repository: the URL must start with https://.",
    });
    await tick();
    jest.advanceTimersByTime(10_000);
    await tick();

    expect(input.value).toBe(refused);
    expect(view.container.querySelector('[data-testid="command-notice"]')).toBeNull();
  } finally {
    jest.useRealTimers();
    connection.send = previousSend;
    connection.state = previousState;
  }
});

test("first run states what a Codebase run writes and never executes", () => {
  codebase.state = null;
  const view = render(CodebaseOverview);

  const empty = view.container.querySelector('[data-testid="codebase-empty"]');
  const text = empty?.textContent?.replace(/\s+/g, " ").trim() ?? "";
  expect(text).toContain("No project sheet yet");
  expect(text).toContain("without running its commands");
  expect(text).toContain(".omp/codebase/");
  expect(text).toContain(".omp/skills/");
  expect(text).toContain(`${SKILL_TABS.length} project-specific Agent Skills`);
  expect(text).toContain("switching views");
  expect(view.container.querySelector('[data-testid="codebase-sheet"]')).toBeNull();
});

test("published artifacts render the sheet instead of the first-run explanation", () => {
  codebase.state = state({});
  const view = render(CodebaseOverview);

  expect(view.container.querySelector('[data-testid="codebase-empty"]')).toBeNull();
  expect(view.container.querySelector('[data-testid="codebase-sheet"]')).not.toBeNull();
});

const AGENT_WIDGETS = [
  ["sheet", "Data Sheet"],
  ["discover-testing-strategy", "Testing Strategy"],
  ["discover-naming-conventions", "Naming Conventions"],
  ["discover-coding-conventions", "Coding Conventions"],
  ["discover-architecture-boundaries", "Architecture & Boundaries"],
  ["discover-glossary", "Glossary Agent"],
  ["discover-pr-style", "PR Style"],
  ["discover-pr-knowledge", "PR Comment Knowledge"],
] as const;

function readinessState(): CodebaseStatePayload {
  const payload = state({});
  payload.agents = AGENT_WIDGETS.map(([id, label]) => ({
    id,
    label,
    command: `/${id === "sheet" ? "discover-sheet" : id}`,
    state: "idle",
    startedAt: null,
    endedAt: null,
    error: null,
    artifact: {
      name: id === "sheet" ? "sheet.json" : null,
      path: id === "sheet" ? ".omp/codebase/sheet.json" : null,
      exists: id === "sheet",
    },
    prompt: null,
  }));
  payload.setup = [
    {
      id: "design",
      label: "Design system",
      satisfied: true,
      reasons: [],
      running: false,
      error: null,
    },
    {
      id: "ast-grep",
      label: "ast-grep rules",
      satisfied: false,
      reasons: ["sgconfig.yml declares no ruleDirs."],
      running: false,
      error: null,
    },
  ];
  return payload;
}

test("the Overview renders one widget per discovery agent with its artifact and last run", () => {
  codebase.state = readinessState();
  const view = render(CodebaseOverview);

  const widgets = [...view.container.querySelectorAll('[data-testid="codebase-agent-widget"]')];
  expect(widgets.map((widget) => widget.getAttribute("data-agent"))).toEqual(
    AGENT_WIDGETS.map(([id]) => id),
  );
  const sheet = widgets[0]!;
  expect(sheet.querySelector('[data-testid="codebase-agent-artifact"]')?.textContent).toContain(
    ".omp/codebase/sheet.json",
  );
  const glossary = widgets[5]!;
  expect(glossary.querySelector('[data-testid="codebase-agent-artifact"]')?.textContent).toContain(
    "No published artifact",
  );
  expect(glossary.querySelector('[data-testid="codebase-agent-run"]')?.textContent).toContain(
    "Never run",
  );
});

test("clicking an agent widget opens that agent's page", async () => {
  codebase.state = readinessState();
  const view = render(CodebaseOverview);
  const widget = view.container.querySelector('[data-agent="discover-pr-style"]');
  expect(widget).not.toBeNull();
  await fireEvent.click(widget!);
  expect(layout.activeWorkspaceTab?.id).toBe("discover-pr-style");
  expect(layout.activeWorkspaceTab?.kind).toBe("agent");
});

test("an unsatisfied setup step renders one start control and sends its step", async () => {
  codebase.state = readinessState();
  const sends = recordSends();
  try {
    const view = render(CodebaseOverview);
    const steps = [...view.container.querySelectorAll('[data-testid="codebase-setup-step"]')];
    expect(steps.map((step) => step.getAttribute("data-step"))).toEqual(["design", "ast-grep"]);
    const design = steps[0]!;
    expect(design.getAttribute("data-satisfied")).toBe("true");
    expect(design.textContent).toContain("Ready");
    expect(design.querySelector('[data-testid="codebase-setup-start"]')).toBeNull();
    const astGrep = steps[1]!;
    expect(astGrep.textContent).toContain("Needs setup");
    expect(astGrep.textContent).not.toContain("sgconfig.yml declares no ruleDirs.");
    expect(astGrep.querySelector('[data-testid="codebase-setup-reasons"]')).toBeNull();
    const starts = astGrep.querySelectorAll('[data-testid="codebase-setup-start"]');
    expect(starts).toHaveLength(1);
    await fireEvent.click(starts[0]!);
    expect(sends.sent).toEqual([{ type: "startCodebaseSetup", step: "ast-grep" }]);
  } finally {
    sends.restore();
  }
});

test("a remote target renders no setup widget", () => {
  const payload = remoteState();
  payload.setup = [];
  codebase.state = payload;
  const view = renderWorkspace();
  expect(view.container.querySelector('[data-testid="codebase-setup"]')).toBeNull();
  expect(view.container.querySelectorAll('[data-testid="codebase-agent-widget"]').length).toBe(0);
});

test("a live setup run shows its activity and stop, and settles without a reload", async () => {
  codebase.state = readinessState();
  const sends = recordSends();
  try {
    const view = render(CodebaseOverview);
    codebase.handleEvent({
      type: "codebaseSetupStarted",
      step: "ast-grep",
      runId: "run-1",
      startedAt: "2026-12-04T10:00:00.000Z",
    });
    await tick();
    codebase.handleEvent({ type: "codebaseSetupActivity", step: "ast-grep", text: "Writing sgconfig.yml" });
    await tick();
    const running = view.container.querySelector('[data-testid="codebase-setup-running"]');
    expect(running).not.toBeNull();
    expect(view.container.querySelector('[data-testid="codebase-setup-activity"]')?.textContent).toContain(
      "Writing sgconfig.yml",
    );
    const stop = view.container.querySelector('[data-testid="codebase-setup-stop"]');
    expect(stop).not.toBeNull();
    await fireEvent.click(stop!);
    expect(sends.sent).toEqual([{ type: "stopCodebaseSetup" }]);

    codebase.handleEvent({ type: "codebaseSetupStopped", step: "ast-grep", completed: false });
    const settled = readinessState();
    settled.setup = settled.setup!.map((step) =>
      step.id === "ast-grep"
        ? { ...step, satisfied: true, reasons: [], error: null }
        : step,
    );
    codebase.handleEvent({ type: "codebaseState", state: settled });
    await tick();
    const astGrep = view.container.querySelector('[data-step="ast-grep"]');
    expect(astGrep?.getAttribute("data-satisfied")).toBe("true");
    expect(astGrep?.querySelector('[data-testid="codebase-setup-start"]')).toBeNull();
  } finally {
    sends.restore();
  }
});
