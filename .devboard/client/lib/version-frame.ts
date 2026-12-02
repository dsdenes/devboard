/**
 * The pure projector for one pushed `versionState` frame.
 *
 * The frame is protocol data: it arrives over the transport and answers what
 * the page must show and whether the server is handing off to a replacement.
 * Nothing here reads or writes the connection, so a schema change is one edit
 * with no transport lifecycle in the way.
 */

import type { VersionState } from "./types";

/** The replacement one `versionState` frame reports, with its shown reason. */
export type ReplacementState = NonNullable<VersionState["replacement"]>;

/** What one `versionState` frame says, as plain data for the connection store. */
export interface VersionFrame {
  /** The version fields the status bar renders. */
  version: VersionState;
  /** True when the server has a Gitea address for harness-owned reporting. */
  feedbackEnabled: boolean;
  /** True when an update is waiting for the current work to finish. */
  upgradePending: boolean;
  /** True when the frame says the server is handing off to a replacement. */
  restartRequested: boolean;
  /** The replacement failure the frame reports, or `null` when it names none. */
  replacement: ReplacementState | null;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

/** True when a frame carries the version fields the status bar reads. */
function isVersionState(value: Record<string, unknown>): boolean {
  return (
    value.type === "versionState" &&
    (value.running === null || typeof value.running === "string") &&
    (value.installed === null || typeof value.installed === "string") &&
    (value.latest === null || typeof value.latest === "string") &&
    typeof value.stale === "boolean"
  );
}

/** The replacement a `versionState` frame reports, or `null` when it names none. */
function replacementOf(message: Record<string, unknown>): ReplacementState | null {
  if (!isObject(message.replacement)) return null;
  const replacement = message.replacement;
  return {
    running:
      replacement.running === null || typeof replacement.running === "string"
        ? (replacement.running as string | null)
        : null,
    installed:
      replacement.installed === null || typeof replacement.installed === "string"
        ? (replacement.installed as string | null)
        : null,
    error:
      typeof replacement.error === "string"
        ? replacement.error
        : "The replacement could not start.",
  };
}

/**
 * Projects a `versionState` frame, or answers `null` when the frame is not
 * one. The replacement is reported both inside `version` — where the status
 * bar renders it — and on its own, so the caller forwards the failure without
 * re-reading the frame.
 */
export function versionOf(message: Record<string, unknown>): VersionFrame | null {
  if (!isVersionState(message)) return null;
  const replacement = replacementOf(message);
  return {
    version: {
      running: message.running as string | null,
      installed: message.installed as string | null,
      latest: message.latest as string | null,
      stale: message.stale as boolean,
      source: message.source === true,
      replacement,
    },
    feedbackEnabled: message.feedbackEnabled === true,
    upgradePending: message.upgradePending === true,
    restartRequested: message.restarting === true || message.serverRestarting === true,
    replacement,
  };
}
