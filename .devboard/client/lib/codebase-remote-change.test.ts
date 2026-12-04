import { describe, expect, test } from "bun:test";
import type { ConnectionStore } from "./connection.svelte";
import { CodebaseStore } from "./codebase.svelte";
import type { CodebaseStatePayload } from "./types";

/** An open socket, so only the server's state decides the disabled set. */
class OpenSocket {
  open = true;

  send(): boolean {
    return true;
  }
}

/** An open socket that keeps every frame the control dispatched. */
class RecordingSocket {
  open = true;
  readonly sent: unknown[] = [];

  send(command: unknown): boolean {
    this.sent.push(command);
    return true;
  }
}

function payload(changes: Partial<CodebaseStatePayload>): CodebaseStatePayload {
  return {
    active: false,
    starting: false,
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
    remoteAvailable: true,
    retained: [],
    repository: null,
    target: { kind: "host" },
    cloning: null,
    manifest: null,
    freshness: null,
    sheet: null,
    dependencyRepositories: {},
    overviewLinks: {},
    prStyle: null,
    prKnowledge: null,
    glossaries: [],
    glossaryUsage: {},
    glossarySignificance: {},
    decisions: [],
    skills: [],
    ...changes,
  } as CodebaseStatePayload;
}

/** Applies one snapshot the way the connect replay and every poll deliver it. */
function store(changes: Partial<CodebaseStatePayload>): CodebaseStore {
  const codebase = new CodebaseStore(new OpenSocket() as unknown as ConnectionStore);
  codebase.handleEvent({ type: "codebaseState", state: payload(changes) });
  return codebase;
}

describe("codebase remote change controls", () => {
  test("Run all disables the strip before any agent's run exists", () => {
    const codebase = store({ active: false, runningAll: true, cloning: null, busy: null });

    expect(codebase.remoteChangeDisabled).toBe(true);
    expect(codebase.remoteChangeTitle).toBe("Run all is running");
  });

  test("an idle state leaves the strip's controls enabled", () => {
    const codebase = store({ active: false, runningAll: false, cloning: null, busy: null });

    expect(codebase.remoteChangeDisabled).toBe(false);
    expect(codebase.remoteChangeTitle).toBeUndefined();
  });

  test("the clone-to-first-run handoff keeps the strip disabled", () => {
    const codebase = store({ active: false, runningAll: false, starting: true });

    expect(codebase.remoteChangeDisabled).toBe(true);
    expect(codebase.remoteChangeTitle).toBe("A Codebase run is active");
  });
});

describe("codebase remote change senders", () => {
  const retainedUrl = "https://github.com/acme/retained";
  const otherUrl = "https://github.com/acme/other";

  function recording(changes: Partial<CodebaseStatePayload> = {}) {
    const socket = new RecordingSocket();
    const codebase = new CodebaseStore(socket as unknown as ConnectionStore);
    codebase.handleEvent({ type: "codebaseState", state: payload(changes) });
    return { codebase, socket };
  }

  test("an idle strip sends each change command under the server's own name", () => {
    const { codebase, socket } = recording();

    codebase.switchRemote(otherUrl);
    expect(socket.sent).toEqual([{ type: "switchCodebaseRemote", url: otherUrl }]);

    codebase.removeRemote(retainedUrl);
    expect(socket.sent).toEqual([
      { type: "switchCodebaseRemote", url: otherUrl },
      { type: "removeCodebaseRemote", url: retainedUrl },
    ]);

    codebase.remoteUrl = "https://github.com/acme/draft";
    codebase.clearRemote();
    expect(socket.sent).toEqual([
      { type: "switchCodebaseRemote", url: otherUrl },
      { type: "removeCodebaseRemote", url: retainedUrl },
      { type: "clearCodebaseRemote" },
    ]);
    expect(codebase.remoteUrl).toBe("");
  });

  test("switching to the project already selected sends nothing", () => {
    const { codebase, socket } = recording({
      target: { kind: "remote", url: retainedUrl, owner: "acme", repo: "retained", checkout: false },
    });

    codebase.switchRemote(retainedUrl);

    expect(socket.sent).toEqual([]);
  });

  test("an empty URL sends neither a switch nor a remove", () => {
    const { codebase, socket } = recording();

    codebase.switchRemote("");
    codebase.removeRemote("");

    expect(socket.sent).toEqual([]);
  });
});

describe("codebase remote start", () => {
  function recording(changes: Partial<CodebaseStatePayload> = {}) {
    const socket = new RecordingSocket();
    const codebase = new CodebaseStore(socket as unknown as ConnectionStore);
    codebase.handleEvent({ type: "codebaseState", state: payload(changes) });
    return { codebase, socket };
  }

  test("an accepted submission sends one trimmed frame and keeps the field", () => {
    const { codebase, socket } = recording();
    codebase.remoteUrl = "  https://github.com/acme/fresh  ";

    expect(codebase.saveRemote()).toBe(true);
    expect(socket.sent).toEqual([{ type: "saveCodebaseRemote", url: "https://github.com/acme/fresh" }]);
    expect(codebase.remoteUrl).toBe("  https://github.com/acme/fresh  ");
  });

  test("the field keeps the submitted URL and adopts the active target", () => {
    const { codebase } = recording();
    const url = "https://github.com/acme/fresh";
    codebase.remoteUrl = url;
    codebase.saveRemote();

    codebase.handleEvent({
      type: "codebaseState",
      state: payload({ cloning: { url: "https://github.com/acme/other" } }),
    });
    expect(codebase.remoteUrl).toBe(url);

    codebase.handleEvent({ type: "codebaseState", state: payload({ cloning: { url } }) });
    expect(codebase.remoteUrl).toBe(url);

    codebase.handleEvent({
      type: "codebaseState",
      state: payload({
        cloning: null,
        target: { kind: "remote", url, owner: "acme", repo: "fresh", checkout: false },
      }),
    });
    expect(codebase.remoteUrl).toBe(url);
  });

  test("the first snapshot fills the field with the active target", () => {
    const url = "https://github.com/acme/retained";
    const { codebase } = recording({
      target: { kind: "remote", url, owner: "acme", repo: "retained", checkout: false },
    });

    expect(codebase.remoteUrl).toBe(url);
  });

  test("a poll never overwrites a draft for another repository", () => {
    const url = "https://github.com/acme/retained";
    const draft = "https://github.com/acme/other";
    const { codebase } = recording({
      target: { kind: "remote", url, owner: "acme", repo: "retained", checkout: false },
    });
    codebase.remoteUrl = draft;

    codebase.handleEvent({
      type: "codebaseState",
      state: payload({
        target: { kind: "remote", url, owner: "acme", repo: "retained", checkout: false },
      }),
    });

    expect(codebase.remoteUrl).toBe(draft);
  });

  test("switching a saved target fills the field with that target", () => {
    const url = "https://github.com/acme/retained";
    const other = "https://github.com/acme/other";
    const { codebase, socket } = recording({
      target: { kind: "remote", url, owner: "acme", repo: "retained", checkout: false },
    });

    codebase.switchRemote(other);

    expect(codebase.remoteUrl).toBe(other);
    expect(socket.sent).toEqual([{ type: "switchCodebaseRemote", url: other }]);
  });

  test("the active target's URL cannot be saved again", () => {
    const url = "https://github.com/acme/retained";
    const { codebase, socket } = recording({
      target: { kind: "remote", url, owner: "acme", repo: "retained", checkout: false },
    });

    expect(codebase.remoteStartTitle).toBe("This repository is already the active scope");
    expect(codebase.remoteStartDisabled).toBe(true);
    expect(codebase.saveRemote()).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("a refused submission sends nothing and reports it", () => {
    const { codebase, socket } = recording();

    expect(codebase.saveRemote()).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("Run all refuses the remote start without dispatching", () => {
    const { codebase, socket } = recording({
      active: false,
      runningAll: true,
      cloning: null,
      busy: null,
    });
    codebase.remoteUrl = "https://github.com/acme/fresh";

    expect(codebase.remoteStartTitle).toBe("Run all is running");
    expect(codebase.remoteStartDisabled).toBe(true);
    expect(codebase.saveRemote()).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("the clone-to-first-run handoff refuses the remote start too", () => {
    const { codebase, socket } = recording({ active: false, runningAll: false, starting: true });
    codebase.remoteUrl = "https://github.com/acme/fresh";

    expect(codebase.remoteStartTitle).toBe("A Codebase run is active");
    expect(codebase.remoteStartDisabled).toBe(true);
    expect(codebase.saveRemote()).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("every error frame bumps the refusal revision, the repeated message included", () => {
    const { codebase } = recording();
    const before = codebase.errorRevision;

    codebase.handleEvent({ type: "codebaseError", message: "Could not clone the repository." });
    codebase.handleEvent({ type: "codebaseError", message: "Could not clone the repository." });

    expect(codebase.errorRevision).toBe(before + 2);
  });

  test("entering a saved target clears the previous run's local error", () => {
    const { codebase } = recording();
    codebase.handleEvent({
      type: "codebaseError",
      message: "The Data Sheet run failed: gone",
      agent: "discover-sheet",
    });
    expect(codebase.error).not.toBeNull();

    codebase.handleEvent({
      type: "codebaseState",
      state: payload({
        target: {
          kind: "remote",
          url: "https://github.com/acme/retained",
          owner: "acme",
          repo: "retained",
          checkout: false,
        },
      }),
    });

    expect(codebase.error).toBeNull();
    expect(codebase.errorAgent).toBeNull();
  });
});

describe("codebase start controls", () => {
  test("an idle state leaves both start controls enabled", () => {
    const codebase = store({ active: false, starting: false, cloning: null, busy: null });

    expect(codebase.startDisabled).toBe(false);
    expect(codebase.startTitle).toBeUndefined();
    expect(codebase.agentStartDisabled("sheet")).toBe(false);
    expect(codebase.agentStartTitle("sheet")).toBeUndefined();
  });

  test("a running clone refuses both starts without dispatching", () => {
    const socket = new RecordingSocket();
    const codebase = new CodebaseStore(socket as unknown as ConnectionStore);
    codebase.handleEvent({
      type: "codebaseState",
      state: payload({ active: false, cloning: { url: "https://github.com/acme/repo" } }),
    });

    expect(codebase.startDisabled).toBe(true);
    expect(codebase.startTitle).toBe("A repository clone is running");
    expect(codebase.agentStartDisabled("sheet")).toBe(true);
    expect(codebase.agentStartTitle("sheet")).toBe("A repository clone is running");
    expect(codebase.start()).toBe(false);
    expect(codebase.startAgent("sheet")).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("the clone-to-first-run handoff refuses both starts too", () => {
    const socket = new RecordingSocket();
    const codebase = new CodebaseStore(socket as unknown as ConnectionStore);
    codebase.handleEvent({
      type: "codebaseState",
      state: payload({ active: false, starting: true }),
    });

    expect(codebase.startDisabled).toBe(true);
    expect(codebase.startTitle).toBe("A Codebase run is active");
    expect(codebase.agentStartDisabled("sheet")).toBe(true);
    expect(codebase.agentStartTitle("sheet")).toBe("A Codebase run is active");
    expect(codebase.start()).toBe(false);
    expect(codebase.startAgent("sheet")).toBe(false);
    expect(socket.sent).toEqual([]);
  });

  test("an active run keeps its agent-specific wording", () => {
    const codebase = store({
      active: true,
      activeAgent: "sheet",
      agents: [
        {
          id: "sheet",
          label: "Data Sheet",
          command: "/discover-sheet",
          state: "running",
          startedAt: null,
          endedAt: null,
          error: null,
          prompt: null,
        },
      ],
    });

    expect(codebase.startTitle).toBe("Data Sheet is running");
    expect(codebase.agentStartTitle("sheet")).toBe("Data Sheet is running");
    expect(codebase.agentStartTitle("discover-glossary")).toBe("Data Sheet is running");
  });
});
