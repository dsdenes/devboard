import { afterAll, afterEach, expect, test } from "bun:test";
import { GlobalRegistrator } from "@happy-dom/global-registrator";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();

afterAll(() => {
  if (GlobalRegistrator.isRegistered) GlobalRegistrator.unregister();
});

// Static imports evaluate before the DOM globals exist, so the component loads
// after registration.
const { cleanup, render } = await import("@testing-library/svelte");
const { default: FlowCommitDetail } = await import("./FlowCommitDetail.svelte");

const checkpoint = {
  id: "checkpoint-abc1234",
  timestamp: "2026-01-01T00:00:00.000Z",
  summary: "feat: the recorded unit",
  files: [],
  commit: "abc1234",
  verification: "passed" as const,
  command: "cargo test --workspace",
  output: "test result: ok. 12 passed; 0 failed\n",
  commitUrl: "https://forge.test/acme/fixture/commit/abc1234deadbeef",
  checksUrl: "https://forge.test/acme/fixture/commit/abc1234deadbeef/checks",
  ciUrl: "https://forge.test/acme/fixture/actions/runs/42",
};

afterEach(() => {
  cleanup();
});

test("a commit names its short sha, forge page, local check, and CI run", () => {
  render(FlowCommitDetail, { checkpoint });

  const header = document.querySelector('[data-testid="flow-checkpoint"] .panel__header');
  expect(header?.textContent).toContain("Commit");
  expect(header?.textContent).toContain("abc1234");

  const commitLink = document.querySelector('[data-testid="flow-checkpoint-commit-link"]');
  expect(commitLink?.getAttribute("href")).toBe(checkpoint.commitUrl);
  expect(commitLink?.textContent).toContain("View this commit on the forge");

  const purpose = document.querySelector('[data-testid="flow-checkpoint-purpose"]');
  expect(purpose?.textContent).toContain("deterministic command result");
  expect(purpose?.textContent).toContain("not an LLM review");
  expect(purpose?.textContent).toContain("not a CI gateway");

  const command = document.querySelector('[data-testid="flow-checkpoint-command"]');
  expect(command?.textContent).toBe("cargo test --workspace");
  const output = document.querySelector('[data-testid="flow-checkpoint-output"]');
  expect(output?.textContent).toContain("12 passed");

  const ci = document.querySelector('[data-testid="flow-checkpoint-ci"]');
  expect(ci?.getAttribute("href")).toBe(checkpoint.ciUrl);
  expect(ci?.getAttribute("data-kind")).toBe("run");
  expect(ci?.getAttribute("aria-label")).toContain("Open the CI run");

  const changes = document.querySelector('[data-testid="flow-commit-changes"]');
  expect(changes?.textContent).toContain("Changed files");
  expect(
    document.querySelector('[data-testid="flow-commit-changes-count"]')?.textContent,
  ).toContain("0 files");
  expect(
    document.querySelector('[data-testid="flow-commit-changes-empty"]')?.textContent,
  ).toContain("No changed files were recorded for this commit.");
  // The count lives once, above the stack, not again in the metadata grid.
  expect(document.querySelector('[data-testid="flow-checkpoint"]')?.textContent).not.toContain(
    "Files",
  );
});

test("a commit without a reported run falls back to its checks page", () => {
  render(FlowCommitDetail, {
    checkpoint: { ...checkpoint, ciUrl: "" },
  });

  const ci = document.querySelector('[data-testid="flow-checkpoint-ci"]');
  expect(ci?.getAttribute("href")).toBe(checkpoint.checksUrl);
  expect(ci?.getAttribute("data-kind")).toBe("checks");
  expect(ci?.getAttribute("aria-label")).toContain("Open the checks");
  const note = document.querySelector('[data-testid="flow-checkpoint-ci-note"]');
  expect(note?.textContent).toContain("no CI run");
});

test("a commit that was never pushed says where its links will appear", () => {
  render(FlowCommitDetail, {
    checkpoint: {
      ...checkpoint,
      command: "",
      output: "",
      commitUrl: "",
      checksUrl: "",
      ciUrl: "",
      verification: "not-run",
    },
  });

  expect(
    document.querySelector('[data-testid="flow-checkpoint-commit-link"]'),
  ).toBeNull();
  const command = document.querySelector('[data-testid="flow-checkpoint-command"]');
  expect(command?.textContent).toContain("No command was recorded");
  const note = document.querySelector('[data-testid="flow-checkpoint-ci-note"]');
  expect(note?.textContent).toContain("No CI link yet");
});
