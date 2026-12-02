import type { AdrRecord, Lane, LifecycleWork } from "./types";

/**
 * The Goal mode's operator-facing copy. Every function here is pure over the
 * state its surface already reads, so a wording, pluralization, or label
 * change touches this module alone and the store keeps mirroring frames.
 */

/** The operation flags a manual run's refusal tooltip reads, in wording order. */
export interface RunStartState {
  creationActive: boolean;
  revisionActive: boolean;
  skillsPrepActive: boolean;
  manualRunActive: boolean;
  lifecycleActive: boolean;
  running: boolean;
}

/** The readiness a lifecycle start needs before it can be dispatched. */
export interface LifecycleReadinessState {
  goalReady: boolean;
  skillsPrepared: boolean;
}

export interface LifecycleButtonState extends LifecycleReadinessState {
  lifecycleActive: boolean;
}

/** Why a manual run cannot start now, or `undefined` when it can. */
export function runStartTitle(state: RunStartState): string | undefined {
  if (state.creationActive) return "Goal creation is active. Wait for it to finish.";
  if (state.revisionActive) return "The goal is being revised. Wait for it to finish.";
  if (state.skillsPrepActive) {
    return "Skills are being prepared. Wait for it to finish.";
  }
  if (state.manualRunActive || (!state.lifecycleActive && state.running)) {
    return "A run is active. Interrupt it before starting another.";
  }
  if (state.lifecycleActive) return "Interrupt the lifecycle and resolve the ADRs manually.";
  return undefined;
}

/** Why the lifecycle cannot start now, or `undefined` when it can. */
export function startLifecycleTitle(state: LifecycleReadinessState): string | undefined {
  if (!state.goalReady) return "Save a non-empty goal before starting the lifecycle.";
  if (!state.skillsPrepared) {
    return "Prepare skills before starting the lifecycle.";
  }
  return undefined;
}

/** The lifecycle button's tooltip: stopping is always offered once it runs. */
export function lifecycleButtonTitle(state: LifecycleButtonState): string | undefined {
  return state.lifecycleActive
    ? "Stop the lifecycle and its current run."
    : startLifecycleTitle(state);
}

/** The activity history's summary, counted and pluralized. */
export function previousActionsLabel(count: number): string {
  return count === 1 ? "1 previous action" : `${count} previous actions`;
}

/** The lifecycle's current work, named by its own frame or its record title. */
export function lifecycleWorkTitle(
  work: LifecycleWork | null,
  records: readonly AdrRecord[],
): string | null {
  if (work === null) return null;
  if (work.kind === "epic") return `Epic #${work.id}`;
  return records.find((record) => record.file === work.id)?.title ?? work.id;
}

/** The lane's list and tab caption, with its retry attempt when it has one. */
export function laneLabel(lane: Lane): string {
  const base =
    lane.kind === "generation"
      ? "Epic generation"
      : lane.kind === "adr"
        ? (lane.record?.title ?? lane.record?.file ?? "Record resolution")
        : `Epic #${lane.epic?.number ?? ""}`;
  return lane.attempt > 1 ? `${base} (attempt ${lane.attempt})` : base;
}

/** The lane panel's identity: its text and the epic's link when it has one. */
export function laneIdentity(lane: Lane): { text: string; url: string | null } {
  if (lane.kind === "generation") return { text: "Epic generation", url: null };
  if (lane.kind === "adr") {
    return { text: `${lane.record?.title ?? ""} (${lane.record?.file ?? ""})`, url: null };
  }
  return { text: lane.epic?.title ?? "", url: lane.epic?.url ?? null };
}
