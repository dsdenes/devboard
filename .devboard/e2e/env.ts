/**
 * The suite's `.env` walk and the board credential it supplies.
 *
 * The walk stays inside the checkout that bounds it, so a `.env` the operator
 * keeps elsewhere in the home directory cannot select the board or its token.
 */

import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

import { dotEnvRoot, harnessDir } from "./paths.ts";

/**
 * The checkout that bounds every `.env` the suite may read: `root` itself, or,
 * inside a linked worktree under `.worktree/`, the checkout that spawned it.
 */
export function dotEnvRootFor(root: string): string {
  const checkout = path.resolve(root);
  const parent = path.dirname(checkout);
  return path.basename(parent) === ".worktree" ? path.dirname(parent) : checkout;
}

/** Whether `candidate` is `root` itself or a path below it. */
function insideRoot(candidate: string, root: string): boolean {
  const relative = path.relative(root, candidate);
  return relative === "" || (!relative.startsWith("..") && !path.isAbsolute(relative));
}

/**
 * Every `.env` candidate from `start` up to and including `root`, nearest
 * first. A candidate outside `root` is never returned, so a checkout's
 * `.env` search stops at the checkout that bounds it.
 */
export function dotEnvCandidates(start: string, root: string): string[] {
  const boundary = path.resolve(root);
  const candidates: string[] = [];
  let directory = path.resolve(start);
  while (insideRoot(directory, boundary)) {
    candidates.push(path.join(directory, ".env"));
    if (directory === boundary) break;
    const parent = path.dirname(directory);
    if (parent === directory) break;
    directory = parent;
  }
  return candidates;
}

export interface DotEnvScope {
  /** Where the search starts; the harness directory by default. */
  start?: string;
  /** The last directory the search may read; the bounding checkout by default. */
  root?: string;
  /** The process environment by default. */
  env?: NodeJS.ProcessEnv;
}

/**
 * Loads every `.env` at or below the bounding root, nearest first, taking each
 * key from the first file that defines it, without overriding a value the
 * caller already set. A worktree's own root often holds a partial `.env` that
 * pins one value; the checkout that spawned it supplies the rest. A `.env`
 * above that checkout is never read.
 */
export function loadDotEnv(scope: DotEnvScope = {}): void {
  const env = scope.env ?? process.env;
  const candidates = dotEnvCandidates(scope.start ?? harnessDir, scope.root ?? dotEnvRoot);
  for (const file of candidates) {
    if (!existsSync(file)) continue;
    for (const line of readFileSync(file, "utf8").split("\n")) {
      const match = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)\s*$/.exec(line);
      if (match === null) continue;
      const [, key, raw] = match;
      if (key === undefined || raw === undefined || env[key] !== undefined) continue;
      env[key] = raw.replace(/^(['"])(.*)\1$/, "$2");
    }
  }
}

export function giteaUrl(): string {
  const value = process.env.DEVBOARD_GITEA_URL;
  if (value === undefined || value.trim() === "") {
    throw new Error("the suite needs DEVBOARD_GITEA_URL");
  }
  return value.trim().replace(/\/+$/, "");
}

export function giteaToken(): string {
  const value = process.env.GITEA_TOKEN ?? process.env.DEVBOARD_GITEA_TOKEN;
  if (value === undefined || value.trim() === "") {
    throw new Error("the suite needs GITEA_TOKEN");
  }
  return value.trim();
}

export function repository(): string {
  return process.env.DEVBOARD_SUITE_REPOSITORY?.trim() || "dsdenes/devboard";
}
