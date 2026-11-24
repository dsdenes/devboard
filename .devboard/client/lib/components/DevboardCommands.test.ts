import { afterEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist, so the component and
// the store load after registration.
const { cleanup, render } = await import("@testing-library/svelte");
const { default: DevboardCommands } = await import("./DevboardCommands.svelte");
const { commandRows, ompCommands } = await import("../omp-commands.svelte");

afterEach(() => {
  cleanup();
  ompCommands.commands = [];
  ompCommands.loaded = false;
});

test("renders one read-only row per command with its invocation, hint, and labels", () => {
  ompCommands.commands = commandRows([
    {
      name: "background-agent-auto-scout",
      description: "Survey the repository.",
      argumentHint: "[scan directory]",
      managed: true,
      backgroundAgent: true,
      discover: false,
    },
    {
      name: "discover-pr-knowledge",
      description: "Collect durable implementation knowledge.",
      argumentHint: "[count|all] [owner/repo]",
      managed: true,
      backgroundAgent: false,
      discover: true,
    },
    {
      name: "house-rule",
      description: "The host's own command.",
      argumentHint: "",
      managed: false,
      backgroundAgent: false,
      discover: false,
    },
  ]);
  ompCommands.loaded = true;

  const { container } = render(DevboardCommands);

  const rows = [...container.querySelectorAll<HTMLElement>('[data-testid="omp-command"]')];
  expect(rows.map((row) => row.getAttribute("data-command"))).toEqual([
    "background-agent-auto-scout",
    "discover-pr-knowledge",
    "house-rule",
  ]);
  expect(rows[0]?.textContent).toContain("/background-agent-auto-scout");
  expect(rows[0]?.textContent).toContain("Survey the repository.");
  expect(
    rows[0]?.querySelector('[data-testid="omp-command-argument-hint"]')?.textContent?.trim(),
  ).toBe("[scan directory]");
  expect(
    rows[0]?.querySelector('[data-testid="omp-command-background-agent"]')?.textContent?.trim(),
  ).toBe("Background agent");
  expect(rows[0]?.querySelector('[data-testid="omp-command-managed"]')?.textContent?.trim()).toBe(
    "Managed",
  );
  expect(rows[0]?.querySelector('[data-testid="omp-command-discover"]')).toBeNull();

  expect(rows[1]?.textContent).toContain("/discover-pr-knowledge");
  expect(rows[1]?.textContent).toContain("Collect durable implementation knowledge.");
  expect(
    rows[1]?.querySelector('[data-testid="omp-command-argument-hint"]')?.textContent?.trim(),
  ).toBe("[count|all] [owner/repo]");
  expect(rows[1]?.querySelector('[data-testid="omp-command-discover"]')?.textContent?.trim()).toBe(
    "Discover",
  );
  expect(rows[1]?.querySelector('[data-testid="omp-command-managed"]')?.textContent?.trim()).toBe(
    "Managed",
  );
  expect(rows[1]?.querySelector('[data-testid="omp-command-background-agent"]')).toBeNull();

  expect(rows[2]?.querySelector('[data-testid="omp-command-background-agent"]')).toBeNull();
  expect(rows[2]?.querySelector('[data-testid="omp-command-discover"]')).toBeNull();
  expect(rows[2]?.querySelector('[data-testid="omp-command-managed"]')).toBeNull();
  expect(rows[2]?.querySelector('[data-testid="omp-command-argument-hint"]')).toBeNull();

  // The page reports the catalog; it never offers an action of its own.
  for (const row of rows) {
    expect(
      row.querySelectorAll("button, input, select, textarea, a, [role=button]").length,
    ).toBe(0);
  }
});

test("managed rows lead the list whatever order the server sent", () => {
  ompCommands.commands = commandRows([
    {
      name: "zeta-host",
      description: "",
      argumentHint: "",
      managed: false,
      backgroundAgent: false,
      discover: false,
    },
    {
      name: "discover-pr-style",
      description: "",
      argumentHint: "",
      managed: true,
      backgroundAgent: false,
      discover: true,
    },
    {
      name: "alpha-host",
      description: "",
      argumentHint: "",
      managed: false,
      backgroundAgent: false,
      discover: false,
    },
  ]);

  expect(ompCommands.commands.map((row) => row.name)).toEqual([
    "discover-pr-style",
    "alpha-host",
    "zeta-host",
  ]);
});

test("a malformed row is dropped instead of rendering a name it never had", () => {
  expect(
    commandRows([
      { description: "no name" },
      null,
      "pr-style",
      { name: "", description: "empty", argumentHint: "", managed: true },
      { name: "pr-style", description: 7, managed: "true" },
    ]),
  ).toEqual([
    {
      name: "pr-style",
      description: "",
      argumentHint: "",
      managed: false,
      backgroundAgent: false,
      discover: false,
    },
  ]);
});

test("the empty state names the commands root only after the catalog loaded", () => {
  const { container } = render(DevboardCommands);
  expect(container.querySelector('[data-testid="omp-commands-empty"]')?.textContent?.trim()).toBe(
    "Loading the OMP command catalog…",
  );

  ompCommands.loaded = true;
  const loaded = render(DevboardCommands);
  expect(
    loaded.container.querySelector('[data-testid="omp-commands-empty"]')?.textContent?.trim(),
  ).toBe("No OMP commands are installed in .omp/commands.");
});
