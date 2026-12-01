import { afterEach, expect, jest, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { SKILL_TABS } from "../discover-format";
import type { DiscoverStatePayload } from "../types";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the component and
// the testing library load after registration.
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: DiscoverOverview } = await import("./DiscoverOverview.svelte");
const { default: DiscoverWorkspace } = await import("./DiscoverWorkspace.svelte");
const { discover } = await import("../discover.svelte");
const { connection } = await import("../connection.svelte");
const { layout } = await import("../layout.svelte");

afterEach(() => {
  cleanup();
  discover.state = null;
  discover.active = false;
  discover.starting = false;
  discover.runningAll = false;
  discover.remoteUrl = "";
  discover.error = null;
  discover.errorAgent = null;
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

function state(overviewLinks: Record<string, string>): DiscoverStatePayload {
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
  discover.state = state({
    "src/checkout/flow.ts": FILE,
    src: DIRECTORY,
    "package.json": MANIFEST,
  });
  const view = render(DiscoverOverview);

  expect(anchor(view.container, "src/checkout/flow.ts")?.getAttribute("href")).toBe(FILE);
  expect(anchor(view.container, "src")?.getAttribute("href")).toBe(DIRECTORY);
  expect(anchor(view.container, "package.json")?.getAttribute("href")).toBe(MANIFEST);
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(3);
});

test("a missing path, a command, and a boundary stay plain", () => {
  discover.state = state({
    "src/checkout/flow.ts": FILE,
    src: DIRECTORY,
    "package.json": MANIFEST,
  });
  const view = render(DiscoverOverview);

  const kernel = chip(view.container, "src/shared");
  expect(kernel?.tagName).toBe("CODE");
  expect(kernel?.hasAttribute("href")).toBe(false);
  expect(anchor(view.container, "PostgreSQL")).toBeNull();
  expect(anchor(view.container, "bun test")).toBeNull();
  expect(anchor(view.container, "Checkout depends on Orders.")).toBeNull();
});

test("a stack chip keeps its repository link and target", () => {
  discover.state = state({});
  const view = render(DiscoverOverview);
  const stack = anchor(view.container, "TypeScript");

  expect(stack?.getAttribute("href")).toBe("https://github.com/microsoft/TypeScript");
  expect(stack?.getAttribute("target")).toBe("_blank");
});

function stackValue(value: unknown): void {
  (discover.state!.sheet as Record<string, unknown>).stack = leaf(value);
}

function stackSubtitle(container: HTMLElement): string {
  const subtitle = container.querySelector('[data-field="stack"] .panel__subtitle');
  return subtitle?.textContent?.trim().replace(/\s+/g, " ") ?? "";
}

test("an observed empty stack renders no Stack card and no sentinel chip", () => {
  discover.state = state({});
  stackValue([]);
  const view = render(DiscoverOverview);

  expect(card(view.container, "stack")).toBeNull();
  expect(chip(view.container, "None detected.")).toBeNull();
  expect(view.container.textContent).not.toContain("1 entries");
});

test("a stack whose only entry is the sentinel renders no Stack card", () => {
  discover.state = state({});
  stackValue(["None detected."]);
  const view = render(DiscoverOverview);

  expect(card(view.container, "stack")).toBeNull();
  expect(chip(view.container, "None detected.")).toBeNull();
});

test("a one-entry stack counts one entry and renders one chip", () => {
  discover.state = state({});
  stackValue(["Redis 7"]);
  const view = render(DiscoverOverview);
  const stack = card(view.container, "stack");

  expect(stackSubtitle(view.container)).toBe("1 entry");
  expect(stack?.querySelectorAll(".code-chip")).toHaveLength(1);
  expect(chip(view.container, "Redis")).not.toBeNull();
});

test("a three-entry stack counts three entries and one chip each", () => {
  discover.state = state({});
  stackValue(["TypeScript", "Bun", "Vite"]);
  const view = render(DiscoverOverview);
  const stack = card(view.container, "stack");

  expect(stackSubtitle(view.container)).toBe("3 entries");
  expect(stack?.querySelectorAll(".code-chip")).toHaveLength(3);
});

test("an absolute or escaping value stays plain text", () => {
  discover.state = state({});
  const payload = discover.state as DiscoverStatePayload;
  const architecture = payload.sheet?.architecture as {
    contexts: { value: Array<Record<string, unknown>> };
  };
  const escapees = ["/etc/passwd", "../outside.ts", "src/../../escape.ts"];
  architecture.contexts.value[0]!.entryPoints = escapees;
  const view = render(DiscoverOverview);

  for (const text of escapees) {
    expect(chip(view.container, text)?.tagName).toBe("CODE");
  }
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

// The server publishes `overviewLinks` for a host target alone, so a payload
// without the map is the whole client-side contract: every chip stays plain.
test("a payload without overviewLinks keeps every chip plain", () => {
  discover.state = state({});
  const view = render(DiscoverOverview);

  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
  expect(chip(view.container, "src/checkout/flow.ts")?.tagName).toBe("CODE");
  expect(chip(view.container, "src")?.tagName).toBe("CODE");
  expect(anchor(view.container, "package.json")).toBeNull();
  expect(view.container.textContent).toContain("package.json");
});

test("an in-flight clone keeps the active row and names the clone", () => {
  const retained = "https://github.com/acme/retained";
  const fresh = "https://github.com/acme/fresh";
  discover.state = {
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

  const rows = view.container.querySelectorAll('.discover-remote__item[data-active="true"]');
  expect(rows).toHaveLength(1);
  expect(rows[0]?.textContent).toContain(retained);
  const active = rows[0]?.querySelector('[data-testid="discover-remote-switch"]');
  expect(active?.getAttribute("data-url")).toBe(retained);
  expect(active?.getAttribute("aria-current")).toBe("true");
  expect(view.container.querySelector('[data-testid="discover-remote-clear"]')).not.toBeNull();
  expect(view.container.querySelector('[data-testid="discover-remote-cloning"]')?.textContent).toContain(
    fresh,
  );
  // The header keeps naming the project being discovered.
  const title = view.container.querySelector("h1");
  expect(title?.textContent?.trim()).toBe("acme/fresh");
  expect(title?.getAttribute("title")).toBe(fresh);
});

test("a served checkout with saved targets names itself in one active row", () => {
  discover.state = { ...remoteState(), target: { kind: "host" }, repository: "acme/host" };
  const view = renderWorkspace();
  const strip = view.container.querySelector('[data-testid="discover-scope"]');

  // The served row states the scope, so no line above the list repeats it.
  expect(strip?.querySelector('[data-testid="discover-scope-name"]')).toBeNull();
  const active = strip?.querySelectorAll('.discover-remote__item[data-active="true"]') ?? [];
  expect(active).toHaveLength(1);
  expect(active[0]?.textContent).toContain("Served checkout");
  expect(active[0]?.textContent).toContain("acme/host");
  expect(active[0]?.querySelector('[data-testid="discover-remote-clear"]')).not.toBeNull();
  expect(strip?.querySelectorAll('.badge[data-tone="accent"]')).toHaveLength(1);
});

function card(container: HTMLElement, field: string): HTMLElement | null {
  return container.querySelector(`[data-field="${field}"]`);
}

function architectureSection(): Record<string, unknown> {
  return (discover.state!.sheet as Record<string, unknown>).architecture as Record<string, unknown>;
}

test("an unknown shared-kernels leaf renders its reason instead of the empty line", () => {
  discover.state = state({});
  architectureSection().sharedKernels = {
    value: null,
    evidence: ["."],
    confidence: "unknown",
    reason: "The crawl could not read the workspace layout.",
  };
  const view = render(DiscoverOverview);
  const kernels = card(view.container, "shared-kernels");
  const text = kernels?.textContent?.replace(/\s+/g, " ").trim() ?? "";

  expect(kernels).not.toBeNull();
  expect(text).toContain("unknown — The crawl could not read the workspace layout.");
  expect(text).not.toContain("No shared kernel was detected.");
  expect(kernels?.querySelector('[data-testid="discover-shared-kernels"]')).toBeNull();
});

test("an observed empty shared-kernels leaf renders the empty line", () => {
  discover.state = state({});
  architectureSection().sharedKernels = leaf([]);
  const view = render(DiscoverOverview);
  const kernels = card(view.container, "shared-kernels");

  expect(kernels?.textContent).toContain("No shared kernel was detected.");
  expect(kernels?.querySelector(".panel__subtitle")).toBeNull();
  expect(kernels?.querySelector('[data-testid="discover-shared-kernels"]')).toBeNull();
});

test("one shared kernel links to VS Code and counts one kernel", () => {
  discover.state = state({ "src/shared": DIRECTORY });
  const view = render(DiscoverOverview);
  const kernels = card(view.container, "shared-kernels");
  const link = kernels === null ? null : anchor(kernels, "src/shared");

  expect(link?.getAttribute("href")).toBe(DIRECTORY);
  expect(link?.getAttribute("title")).toBe("Open in VS Code");
  expect(
    kernels?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("1 kernel");
});

test("two shared kernels stay plain and count two kernels", () => {
  discover.state = state({});
  architectureSection().sharedKernels = leaf(["src/shared", "src/orders"]);
  const view = render(DiscoverOverview);
  const kernels = card(view.container, "shared-kernels");

  expect(
    kernels?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("2 kernels");
  expect(kernels === null ? null : chip(kernels, "src/shared")?.tagName).toBe("CODE");
  expect(kernels === null ? null : chip(kernels, "src/orders")?.tagName).toBe("CODE");
  expect(view.container.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

test("a missing shared-kernels leaf drops only that card", () => {
  discover.state = state({});
  delete architectureSection().sharedKernels;
  const view = render(DiscoverOverview);

  expect(card(view.container, "shared-kernels")).toBeNull();
  expect(card(view.container, "external-boundaries")).not.toBeNull();
  expect(chip(view.container, "PostgreSQL")).not.toBeNull();
});

test("two external boundaries render one plain chip each and count two systems", () => {
  discover.state = state({});
  architectureSection().externalBoundaries = leaf(["PostgreSQL", "Stripe"]);
  const view = render(DiscoverOverview);
  const boundaries = card(view.container, "external-boundaries");

  expect(boundaries?.querySelectorAll(".code-chip")).toHaveLength(2);
  expect(
    boundaries?.querySelector(".panel__subtitle")?.textContent?.trim().replace(/\s+/g, " "),
  ).toBe("2 systems");
  expect(boundaries?.querySelectorAll('a[href^="vscode://"]')).toHaveLength(0);
});

function contextsValue(value: Array<Record<string, unknown>>): void {
  const payload = discover.state as DiscoverStatePayload;
  const architecture = payload.sheet?.architecture as {
    contexts: { value: Array<Record<string, unknown>> };
  };
  architecture.contexts.value = value;
}

test("a context record with only a path renders no row and no count", () => {
  discover.state = state({});
  contextsValue([{ name: "", path: "src/orders" }]);
  const view = render(DiscoverOverview);

  expect(view.container.querySelectorAll("li.discover-context")).toHaveLength(0);
  expect(view.container.querySelector('[data-testid="discover-contexts"]')).toBeNull();
  const counts = [...view.container.querySelectorAll(".panel__subtitle")].map((element) =>
    element.textContent?.trim().replace(/\s+/g, " ") ?? "",
  );
  expect(counts.some((text) => /^\d+ contexts?$/.test(text))).toBe(false);
});

test("a named context without a path still renders its row", () => {
  discover.state = state({});
  contextsValue([{ name: "Orders", responsibility: "Owns records." }]);
  const view = render(DiscoverOverview);

  const row = view.container.querySelector("li.discover-context");
  expect(row?.getAttribute("data-context")).toBe("Orders");
  expect(row?.textContent).toContain("Owns records.");
});

test("a context's path renders no chip while its entry points do", () => {
  discover.state = state({ "src/checkout": DIRECTORY, "src/checkout/flow.ts": FILE });
  const view = render(DiscoverOverview);
  const row = view.container.querySelector('li.discover-context[data-context="Checkout"]');
  const texts = [...(row?.querySelectorAll(".code-chip") ?? [])].map(
    (element) => element.textContent?.trim() ?? "",
  );

  expect(texts).toEqual(["src/checkout/flow.ts"]);
  expect(anchor(view.container, "src/checkout/flow.ts")?.getAttribute("href")).toBe(FILE);
  expect(anchor(view.container, "src/checkout")).toBeNull();
});

test("a dependency direction renders no row", () => {
  discover.state = state({});
  const view = render(DiscoverOverview);

  expect(view.container.textContent).not.toContain("Checkout depends on Orders.");
});

function commandsValue(value: Record<string, unknown>): void {
  (discover.state!.sheet as Record<string, unknown>).commands = value;
}

function coverageText(container: HTMLElement): string {
  return (
    container
      .querySelector('[data-testid="discover-command-coverage"]')
      ?.textContent?.trim()
      .replace(/\s+/g, " ") ?? ""
  );
}

test("a try-out that aliases the suite counts one slot and lists one row", async () => {
  discover.state = state({});
  commandsValue({
    test: leaf("bun test"),
    tryOut: leaf("bun test"),
    build: leaf("bun run build"),
  });
  const view = render(DiscoverOverview);
  const rows = (): number =>
    view.container.querySelectorAll('[data-testid="discover-command-list"] tbody tr').length;

  expect(coverageText(view.container)).toBe("2 of 7 found");
  expect(rows()).toBe(2);

  await fireEvent.click(view.container.querySelector('[data-testid="discover-command-coverage"]')!);

  expect(coverageText(view.container)).toBe("2 of 7 found");
  expect(rows()).toBe(7);
});

test("a sheet that records no command reads zero of every slot", () => {
  discover.state = state({});
  commandsValue({});
  const view = render(DiscoverOverview);

  expect(coverageText(view.container)).toBe("0 of 8 found");
});

function testingLevels(value: unknown, confidence: string): void {
  const testing = (discover.state!.sheet as Record<string, unknown>).testing as Record<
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
  discover.state = state({});
  testingLevels(null, "unknown");
  const view = render(DiscoverOverview);
  const testing = card(view.container, "testing");
  const text = testing?.textContent?.replace(/\s+/g, " ") ?? "";

  expect(testing?.querySelector(".panel__subtitle")).toBeNull();
  expect(text).not.toContain("0 levels");
  expect(text).not.toContain("0 tests");
  expect(text).toContain("No test files were found in the crawled files.");
});

test("an observed levels leaf counts its level and its test in the subtitle", () => {
  discover.state = state({});
  const view = render(DiscoverOverview);
  const subtitle = card(view.container, "testing")?.querySelector(".panel__subtitle");

  expect(subtitle?.textContent?.trim().replace(/\s+/g, " ")).toBe("1 level · 1 test");
});

function remoteState(): DiscoverStatePayload {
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
  layout.mode = "discover";
  return render(DiscoverWorkspace, {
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
  discover.state = remoteState();
  const view = renderWorkspace();

  const input = view.container.querySelector('[data-testid="discover-remote-url"]');
  expect(labelText(view.container, "discover-remote-url")).toBe("GitHub repository URL");
  expect(exposedName(view.container, input)).toBe("GitHub repository URL");
  expect(exposedName(view.container, input)).toBe(labelText(view.container, "discover-remote-url"));

  const row = view.container.querySelector('[data-testid="discover-remote-switch"]');
  const url = row?.getAttribute("data-url") ?? "";
  expect(row?.textContent?.trim()).toBe(url);
  // The accessible name states the action and contains the visible row text,
  // so voice control can say what the row shows.
  expect(exposedName(view.container, row)).toBe(`Switch to ${url}`);
  expect(exposedName(view.container, row)).toContain(row?.textContent?.trim() ?? "");
  expect(row?.getAttribute("aria-current")).toBe("true");

  const served = view.container.querySelector('[data-testid="discover-remote-clear"]');
  expect(served?.textContent).toContain("Served checkout");
  expect(exposedName(view.container, served)).toContain("served checkout");

  const panel = view.container.querySelector('[data-testid="discover-scope"]');
  expect(exposedName(view.container, panel)).toBe("Discover scope");
  expect(exposedName(view.container, panel)).toBe(
    panel?.querySelector("h2")?.textContent?.trim() ?? "",
  );
});

test("the URL field shows the active target after a reload", () => {
  discover.handleEvent({ type: "discoverState", state: remoteState() });
  const view = renderWorkspace();

  const input = view.container.querySelector('[data-testid="discover-remote-url"]');
  expect(input?.getAttribute("value") ?? (input as HTMLInputElement | null)?.value).toBe(
    "https://github.com/acme/retained",
  );
});

test("Run all disables the remote strip's switch, remove, and clear", () => {
  const previous = connection.state;
  connection.state = "open";
  try {
    discover.state = remoteState();
    discover.active = false;
    discover.starting = false;
    discover.runningAll = true;
    const view = renderWorkspace();

    for (const testid of [
      "discover-remote-switch",
      "discover-remote-remove",
      "discover-remote-clear",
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
function twoRetainedRemoteState(): DiscoverStatePayload {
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
    discover.state = twoRetainedRemoteState();
    const view = renderWorkspace();
    const rows = [
      ...view.container.querySelectorAll('[data-testid="discover-remote-switch"]'),
    ];
    expect(rows.map((row) => row.getAttribute("data-url"))).toEqual([
      "https://github.com/acme/retained",
      SECOND,
    ]);

    await fireEvent.click(rows[1]!);
    await tick();

    expect(sends.sent).toEqual([{ type: "switchDiscoverRemote", url: SECOND }]);
  } finally {
    sends.restore();
  }
});

test("one row's Remove sends one frame naming that row's URL alone", async () => {
  const sends = recordSends();
  try {
    discover.state = twoRetainedRemoteState();
    const view = renderWorkspace();
    const buttons = [
      ...view.container.querySelectorAll('[data-testid="discover-remote-remove"]'),
    ];
    expect(buttons.map((button) => button.getAttribute("data-url"))).toEqual([
      "https://github.com/acme/retained",
      SECOND,
    ]);

    await fireEvent.click(buttons[1]!);
    await tick();

    expect(sends.sent).toEqual([{ type: "removeDiscoverRemote", url: SECOND }]);
  } finally {
    sends.restore();
  }
});

test("the strip's Clear sends one clear frame", async () => {
  const sends = recordSends();
  try {
    discover.state = remoteState();
    discover.remoteUrl = "https://github.com/acme/draft";
    const view = renderWorkspace();

    await fireEvent.click(
      view.container.querySelector('[data-testid="discover-remote-clear"]')!,
    );
    await tick();

    expect(sends.sent).toEqual([{ type: "clearDiscoverRemote" }]);
    expect(discover.remoteUrl).toBe("");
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
    discover.state = remoteState();
    const view = renderWorkspace();
    const refused = "http://github.com/octocat/Hello-World";
    const input = view.container.querySelector(
      '[data-testid="discover-remote-url"]',
    ) as HTMLInputElement;

    await fireEvent.input(input, { target: { value: refused } });
    await fireEvent.click(
      view.container.querySelector('[data-testid="discover-remote-start"]')!,
    );
    await tick();

    expect(sent).toEqual([{ type: "saveDiscoverRemote", url: refused }]);
    expect(input.value).toBe(refused);

    discover.handleEvent({
      type: "discoverError",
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

test("first run states what a Discover run writes and never executes", () => {
  discover.state = null;
  const view = render(DiscoverOverview);

  const empty = view.container.querySelector('[data-testid="discover-empty"]');
  const text = empty?.textContent?.replace(/\s+/g, " ").trim() ?? "";
  expect(text).toContain("No project sheet yet");
  expect(text).toContain("without running its commands");
  expect(text).toContain(".omp/discover/");
  expect(text).toContain(".omp/skills/");
  expect(text).toContain(`${SKILL_TABS.length} project-specific Agent Skills`);
  expect(text).toContain("switching views");
  expect(view.container.querySelector('[data-testid="discover-sheet"]')).toBeNull();
});

test("published artifacts render the sheet instead of the first-run explanation", () => {
  discover.state = state({});
  const view = render(DiscoverOverview);

  expect(view.container.querySelector('[data-testid="discover-empty"]')).toBeNull();
  expect(view.container.querySelector('[data-testid="discover-sheet"]')).not.toBeNull();
});
