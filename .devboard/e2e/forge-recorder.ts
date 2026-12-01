/**
 * The recorder the fixture puts ahead of `PATH`, and the log it writes.
 */

import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

import { scratchRoot } from "./paths.ts";

/** The recorder directory the fixture puts ahead of `PATH`. */
export const forgeRecorderDir = path.join(scratchRoot, "bin");
export const ghRecorderLog = path.join(scratchRoot, "forge-gh.log");
export const glabRecorderLog = path.join(scratchRoot, "forge-glab.log");

/** Every recorded `gh`/`glab` invocation, oldest first. */
export function forgeRecorderLines(): string[] {
  const lines: string[] = [];
  for (const log of [ghRecorderLog, glabRecorderLog]) {
    if (!existsSync(log)) continue;
    lines.push(
      ...readFileSync(log, "utf8")
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== ""),
    );
  }
  return lines;
}
