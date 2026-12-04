import { afterEach, beforeEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

// Static imports evaluate before the DOM globals exist.
const { cleanup, fireEvent, render } = await import("@testing-library/svelte");
const { tick } = await import("svelte");
const { default: FlowOverview } = await import("./FlowOverview.svelte");
const { flow } = await import("./lib/flow.svelte");
type Pr = import("./lib/types").FlowPr;

function pr(number: number, state: Pr["state"], checks: Pr["checks"]): Pr {
  return {
    forge: "github",
    number,
    url: `https://forge.test/acme/fixture/pull/${number}`,
    state,
    title: `Stacked request ${number}`,
    mergeable: "mergeable",
    checks,
    failingChecks: checks === "failed" ? ["unit tests"] : [],
    pendingChecks: checks === "pending" ? ["lint"] : [],
  };
}

beforeEach(() => {
  flow.sessionId = "flow-overview";
  flow.status = "idle";
  flow.goal = "";
  flow.prs = [];
  flow.pr = null;
  flow.skills = [];
  flow.goalCreation = null;
  flow.activity = [];
  flow.question = null;
});

afterEach(() => {
  cleanup();
});

test("the stage follows the session: goal, run, then readiness", async () => {
  const { container } = render(FlowOverview);
  const root = () => container.querySelector('[data-testid="flow-overview"]');
  expect(root()?.getAttribute("data-stage")).toBe("1");
  expect(container.querySelector('[data-testid="flow-goal-page"]')).not.toBeNull();

  flow.goal = "A recorded Flow goal";
  await tick();
  expect(root()?.getAttribute("data-stage")).toBe("2");
  expect(container.querySelector('[data-testid="flow-implementation"]')).not.toBeNull();
  expect(container.querySelector('[data-testid="flow-goal-page"]')).toBeNull();

  flow.prs = [pr(7, "draft", "failed"), pr(8, "live", "passed")];
  await tick();
  expect(root()?.getAttribute("data-stage")).toBe("3");
  expect(container.querySelector('[data-testid="flow-readiness"]')).not.toBeNull();
  expect(container.querySelector('[data-testid="flow-stream-pane"]')).toBeNull();
  expect(container.querySelector('[data-testid="flow-tracker-scroll"]')).toBeNull();
});

test("the skills drop-down sits above the stream and opens and closes without moving it", async () => {
  flow.goal = "A recorded Flow goal";
  flow.skills = ["devboard-harness-reference", "devboard-ui-ux"];
  const { container } = render(FlowOverview);
  await tick();

  const skills = container.querySelector('[data-testid="flow-skills"]');
  const stream = container.querySelector('[data-testid="flow-stream-pane"]');
  expect(skills).not.toBeNull();
  expect(
    (skills as Node).compareDocumentPosition(stream as Node) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(skills?.textContent).toContain("Skills (2)");
  expect(container.querySelector('[data-testid="flow-skills-list"]')).toBeNull();

  const scroll = container.querySelector('[data-testid="flow-stream-scroll"]') as HTMLElement;
  scroll.scrollTop = 40;
  await fireEvent.click(container.querySelector('[data-testid="flow-skills-toggle"]') as HTMLElement);
  await tick();
  const names = [...container.querySelectorAll('[data-testid="flow-skill"]')].map((entry) =>
    entry.textContent?.trim(),
  );
  expect(names).toEqual(["devboard-harness-reference", "devboard-ui-ux"]);
  expect(scroll.scrollTop).toBe(40);

  await fireEvent.click(container.querySelector('[data-testid="flow-skills-toggle"]') as HTMLElement);
  await tick();
  expect(container.querySelector('[data-testid="flow-skills-list"]')).toBeNull();
  expect(scroll.scrollTop).toBe(40);
});

test("readiness shows the verdict, ordered rows, badges, and a per-row merge", async () => {
  flow.status = "stopped";
  flow.goal = "A recorded Flow goal";
  flow.prs = [pr(7, "live", "failed"), pr(8, "live", "passed")];
  const { container } = render(FlowOverview);
  await tick();

  const readiness = container.querySelector('[data-testid="flow-readiness"]');
  expect(readiness?.getAttribute("data-verdict")).toBe("blocked");
  expect(container.querySelector('[data-testid="flow-readiness-summary"]')?.textContent).toContain(
    "#7",
  );
  const rows = [...container.querySelectorAll('[data-testid="flow-readiness-row"]')];
  expect(rows.map((row) => row.getAttribute("data-number"))).toEqual(["7", "8"]);
  expect(rows[0]?.textContent).toContain("unit tests");
  expect(
    rows[0]?.querySelector('[data-testid="flow-pr-ci"]')?.getAttribute("data-tone"),
  ).toBe("error");
  expect(
    rows[1]?.querySelector('[data-testid="flow-pr-ci"]')?.getAttribute("data-tone"),
  ).toBe("success");
  expect(
    (container.querySelector('[data-testid="merge-flow-pr-7"]') as HTMLButtonElement).disabled,
  ).toBe(false);
});

test("a request with no checks says so and never reads green", async () => {
  flow.status = "stopped";
  flow.goal = "A recorded Flow goal";
  flow.prs = [{ ...pr(9, "live", "none"), checks: "none" }];
  const { container } = render(FlowOverview);
  await tick();

  expect(container.querySelector('[data-testid="flow-readiness"]')?.getAttribute("data-verdict")).toBe(
    "pending",
  );
  expect(container.querySelector('[data-testid="flow-pr-checks"]')?.textContent).toContain(
    "No checks reported.",
  );
  expect(
    container.querySelector('[data-testid="flow-pr-ci"]')?.getAttribute("data-tone"),
  ).not.toBe("success");
});
