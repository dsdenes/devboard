/**
 * The present-participle busy word of a control's resting label.
 *
 * A control that dispatches a command shows the busy word derived from its own
 * verb until the server confirms. This module owns only that label morphology;
 * it holds no in-flight state.
 */

/**
 * Participles that a mechanical `-ing` rule would get wrong. The mechanical
 * rule handles every other verb this interface uses, including a phrase label
 * such as "Codebase project", which becomes "Discovering…".
 */
const PARTICIPLES: Record<string, string> = {
  cancel: "cancelling",
  commit: "committing",
  plan: "planning",
  reset: "resetting",
  stop: "stopping",
  submit: "submitting",
};

/** `Start` → `Starting…`, `Stop` → `Stopping…`, `Codebase project` → `Discovering…`. */
export function busyWord(label: string): string {
  const verb = label.trim().split(/\s+/)[0] ?? "";
  if (verb.length === 0) return "";
  const lower = verb.toLowerCase();
  const base =
    PARTICIPLES[lower] ??
    (lower.endsWith("e") ? `${lower.slice(0, -1)}ing` : `${lower}ing`);
  return `${base.charAt(0).toUpperCase()}${base.slice(1)}…`;
}
