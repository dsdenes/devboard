import { afterEach, describe, expect, test } from "bun:test";
import type { ConnectionStore } from "./connection.svelte";
import { CodebaseStore } from "./codebase.svelte";
import { notifications } from "./notifications.svelte";

function connect(): CodebaseStore {
  return new CodebaseStore({} as unknown as ConnectionStore);
}

afterEach(() => notifications.clear());

describe("codebase failures", () => {
  test("a run failure stays on its agent's card and off every other surface", () => {
    const codebase = connect();
    const message = "The PR Style run failed: the server exit interrupted the run.";
    codebase.handleEvent({ type: "codebaseError", agent: "discover-pr-style", message });
    expect(codebase.errorAgent).toBe("discover-pr-style");
    expect(codebase.displayError).toBe(message);
    expect(codebase.noticeError).toBeNull();
    expect(notifications.items).toHaveLength(0);
    expect(notifications.live).toHaveLength(0);
  });

  test("a failure that names no agent reaches the notice stack", () => {
    const codebase = connect();
    const message = "Could not clone https://example.com/repo: git exited with status 128.";
    codebase.handleEvent({ type: "codebaseError", message });
    expect(codebase.errorAgent).toBeNull();
    expect(codebase.noticeError).toBe(message);
    expect(notifications.items).toHaveLength(0);
  });

  test("a snapshot read failure reaches the notice stack", () => {
    const codebase = connect();
    codebase.handleEvent({
      type: "codebaseState",
      state: { active: false, error: "The published artifacts could not be read." },
    });
    expect(codebase.noticeError).toBe("The published artifacts could not be read.");
  });

  test("a new run clears the previous failure", () => {
    const codebase = connect();
    codebase.handleEvent({
      type: "codebaseError",
      agent: "sheet",
      message: "The Data Sheet run failed.",
    });
    codebase.handleEvent({ type: "codebaseStarted", agent: "sheet" });
    expect(codebase.displayError).toBeNull();
    expect(codebase.noticeError).toBeNull();
  });

  test("a failure delivered before the first workspace snapshot survives it", () => {
    const codebase = connect();
    const message =
      "The repository clone failed: fatal: Authentication failed for 'https://github.com/acme/private/' (git exited with status 128).";
    codebase.handleEvent({ type: "codebaseError", message });
    codebase.handleEvent({
      type: "codebaseState",
      state: { active: false, agents: [], warnings: [], target: { kind: "host" } },
    });
    expect(codebase.noticeError).toBe(message);
  });

  test("entering a saved target still forgets the previous failure", () => {
    const codebase = connect();
    codebase.handleEvent({
      type: "codebaseState",
      state: { active: false, agents: [], warnings: [], target: { kind: "host" } },
    });
    codebase.handleEvent({ type: "codebaseError", message: "The save failed." });
    codebase.handleEvent({
      type: "codebaseState",
      state: {
        active: false,
        agents: [],
        warnings: [],
        target: { kind: "remote", url: "https://github.com/acme/other" },
      },
    });
    expect(codebase.noticeError).toBeNull();
  });
});
