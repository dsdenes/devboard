/**
 * Filesystem scanning the suite does over fixture state.
 */

import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";

/** Every JSON file under a directory, in a deterministic order. */
export function jsonFiles(root: string): string[] {
  if (!existsSync(root)) return [];
  const found: string[] = [];
  const visit = (directory: string) => {
    for (const entry of readdirSync(directory).sort()) {
      const candidate = path.join(directory, entry);
      const stat = statSync(candidate);
      if (stat.isDirectory()) {
        visit(candidate);
      } else if (entry.endsWith(".json")) {
        found.push(candidate);
      }
    }
  };
  visit(root);
  return found;
}
