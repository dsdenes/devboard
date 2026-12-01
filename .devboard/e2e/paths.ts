/**
 * Every path the operator suite resolves from its own position.
 *
 * Nothing here points a harness path at the checkout under test.
 */

import path from "node:path";
import { fileURLToPath } from "node:url";

import { dotEnvRootFor } from "./env.ts";

export const here = path.dirname(fileURLToPath(import.meta.url));
export const harnessDir = path.resolve(here, "..");
export const repoRoot = path.resolve(harnessDir, "..");

/**
 * The checkout that bounds every `.env` the suite may read: this checkout's
 * root, or, inside a linked worktree under `.worktree/`, the checkout that
 * spawned it.
 */
export const dotEnvRoot = dotEnvRootFor(repoRoot);

export const binary =
  process.env.E2E_DEVBOARD_BIN ?? path.join(harnessDir, "target", "debug", "devboard");
export const staticDir = path.join(harnessDir, "dist");
export const fixturesDir = path.join(here, "fixtures");
export const tmpDir = path.join(harnessDir, ".tmp", "e2e");
export const scratchRoot = path.join(harnessDir, ".test-tmp", "e2e");
export const statePath = path.join(tmpDir, "state.json");
