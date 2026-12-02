/**
 * Where each background family publishes its runtime state, and how the suite
 * clears that state before it starts a family.
 */

import { existsSync, readdirSync, rmSync } from "node:fs";
import path from "node:path";

import type { SuiteState } from "./suite-state.ts";

/** The state directory one family publishes and reads its controls under. */
export function familyRuntimeRoot(
  family: string,
  state: Pick<SuiteState, "repoDir" | "stateDir">,
): string {
  if (family === "watchdog") {
    return path.join(state.repoDir, ".devboard", ".tmp", "watchdog");
  }
  if (family === "mcp-optimizer") {
    return path.join(state.stateDir, "coach");
  }
  if (family === "release-train") {
    return path.join(state.stateDir, "release-train");
  }
  return path.join(state.stateDir, family);
}

function removeRuntimeEntries(directory: string): void {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const candidate = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "control") rmSync(candidate, { recursive: true, force: true });
      else removeRuntimeEntries(candidate);
      continue;
    }
    if (entry.name.startsWith("lock")) rmSync(candidate, { force: true });
  }
}

/**
 * Clears a family's leftovers before a Start: a Stop command a previously
 * signalled worker never consumed would stop the next worker, and a killed
 * worker's lock can name a recycled pid.
 */
export function clearFamilyRuntime(
  family: string,
  state: Pick<SuiteState, "repoDir" | "stateDir">,
): void {
  const root = familyRuntimeRoot(family, state);
  if (existsSync(root)) removeRuntimeEntries(root);
  const work = path.join(state.repoDir, ".devboard", ".tmp", family);
  if (existsSync(work)) removeRuntimeEntries(work);
}
