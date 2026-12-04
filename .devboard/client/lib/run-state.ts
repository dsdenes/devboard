import type { BadgeTone } from "./record-status";
import { relativeTime } from "./relative-time";

/**
 * The one run-state vocabulary every sidebar entry that can start, or is
 * produced by, an agent carries in `data-run-state`. `idle` renders no badge;
 * the other three render a visible badge with their own word.
 */
export type RunState = "idle" | "running" | "failed" | "answer";

/**
 * A mode rail dot's state. `stale` is the rail's own degraded word; every other
 * value is a `RunState`, so the rail and the sidebar read the same precedence.
 */
export type ModeState = "running" | "attention" | "idle" | "stale" | null;

/** A run state as the rail shows it: a wait and a failure both need the operator. */
export function modeStateOf(state: RunState): ModeState {
  switch (state) {
    case "running":
      return "running";
    case "answer":
    case "failed":
      return "attention";
    default:
      return "idle";
  }
}

/**
 * The Issues family's state, shared by the mode rail and its sidebar entry: a
 * waiting question outranks the live lifecycle, whose own failure ranks below.
 */
export function issuesRunState(lifecycle: string, hasQuestion: boolean): RunState {
  if (hasQuestion) return "answer";
  if (lifecycle === "running" || lifecycle === "pausing") return "running";
  if (lifecycle === "failed") return "failed";
  return "idle";
}

/** The Flow session's state, shared by the mode rail and its sidebar entry. */
export function flowRunState(status: string, hasQuestion: boolean): RunState {
  if (hasQuestion) return "answer";
  return status === "running" ? "running" : "idle";
}

/**
 * The Codebase rail's dot: any agent's pending question outranks the live run,
 * and a failed agent or stale artifacts need the operator before the mode
 * reports idle. `busy` is a transient change the operator started.
 */
export function codebaseModeState(facts: {
  active: boolean;
  stale: boolean;
  busy: boolean;
  hasQuestion: boolean;
  hasFailedAgent: boolean;
}): ModeState {
  if (facts.hasQuestion) return "attention";
  if (facts.active) return "running";
  if (facts.hasFailedAgent) return "attention";
  if (facts.stale) return "stale";
  if (facts.busy) return "attention";
  return null;
}

/** The badge tone a run state earns: running is accent, failed error, answer warning. */
export function runStateTone(state: RunState): BadgeTone | undefined {
  switch (state) {
    case "running":
      return "accent";
    case "failed":
      return "error";
    case "answer":
      return "warning";
    default:
      return undefined;
  }
}

/** One Codebase agent's own entry state; a pending question means the run waits. */
export function codebaseAgentRunState(
  status: string | null,
  hasQuestion: boolean,
): RunState {
  if (status === "running" && hasQuestion) return "answer";
  if (status === "running") return "running";
  if (status === "failed") return "failed";
  return "idle";
}

/**
 * The eight-agent Run all suite's own entry state. The Overview entry is the
 * only entry sourced by the suite: starting one agent never marks it.
 */
export function codebaseSuiteRunState(
  runningAll: boolean,
  failed: boolean,
  hasQuestion: boolean,
): RunState {
  if (runningAll && hasQuestion) return "answer";
  if (runningAll) return "running";
  if (failed) return "failed";
  return "idle";
}

/** A background agent entry follows its lifecycle; a pending question wins. */
export function agentLifecycleRunState(lifecycle: string, hasQuestion: boolean): RunState {
  if (hasQuestion) return "answer";
  switch (lifecycle) {
    case "running":
    case "starting":
      return "running";
    case "failed":
      return "failed";
    default:
      return "idle";
  }
}

/** What the last run of one discovery function did, or that it never ran. */
export type CodebaseRunOutcome = "never" | "running" | "answer" | "succeeded" | "failed";

/** One Codebase entry's last-run line: its word, its time, and its tooltip. */
export interface CodebaseRunSummary {
  outcome: CodebaseRunOutcome;
  text: string;
  title: string;
}

/**
 * The one last-run reading every Codebase section, agent, and skill entry
 * shows. A live run or a waiting question names its start; a finished run
 * names its end. "Never run" is a real result, not an idle label: the server
 * resolves a published artifact to a success, so only a function with neither
 * a record nor an artifact reaches it.
 */
export function codebaseRunSummary(
  agent:
    | {
        state?: string | null;
        startedAt?: string | null;
        endedAt?: string | null;
        error?: string | null;
      }
    | null
    | undefined,
  hasQuestion = false,
  now: number = Date.now(),
): CodebaseRunSummary {
  const state = agent?.state ?? "idle";
  const error = agent?.error ?? "";
  const detail = error.length > 0 ? `: ${error}` : "";

  if (state === "running" || state === "answer") {
    const waiting = hasQuestion || state === "answer";
    const at = agent?.startedAt ?? null;
    const elapsed = at === null ? "" : relativeTime(at, now);
    const started = elapsed.length > 0 ? ` · started ${elapsed}` : "";
    return waiting
      ? {
          outcome: "answer",
          text: `Waiting for an answer${started}`,
          title: at === null ? "This run is waiting for an answer." : `Started ${at}`,
        }
      : {
          outcome: "running",
          text: `Running${started}`,
          title: at === null ? "This run is live." : `Started ${at}`,
        };
  }

  const at = agent?.endedAt ?? agent?.startedAt ?? null;
  const relative = at === null ? "" : relativeTime(at, now);
  const when = relative.length > 0 ? ` ${relative}` : "";
  if (state === "succeeded") {
    return {
      outcome: "succeeded",
      text: `Last run succeeded${when}`,
      title:
        at === null
          ? "The last run succeeded; its finish time is unknown."
          : `Succeeded ${at}`,
    };
  }
  if (state === "failed") {
    return {
      outcome: "failed",
      text: `Last run failed${when}`,
      title:
        at === null
          ? `The last run failed${detail}.`
          : `Failed ${at}${detail}`,
    };
  }
  return {
    outcome: "never",
    text: "Never run",
    title: "This discovery has not run in this project yet.",
  };
}
