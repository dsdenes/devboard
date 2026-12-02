/**
 * The one warm-up run per family and the quiet state it leaves behind.
 *
 * Each family is warmed once before the dashboard exists and then seeded far
 * from its next cycle: the suite proves the controls, not a release, and a
 * warm-up cycle's failure would raise the very error notification the suite
 * exists to forbid. This module owns the worker invocation and the family
 * state documents that follow it; the checkout and the dashboard process live
 * in their own sibling modules.
 */

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

import { workerEnvironment } from "./dashboard-process.ts";
import { type Family } from "./families.ts";
import { familyRuntimeRoot } from "./family-runtime.ts";
import { jsonFiles } from "./files.ts";
import type { Prepared } from "./fixture.ts";
import { binary, tmpDir } from "./paths.ts";
import { sleep, waitFor } from "./timing.ts";

const FAR_FUTURE_MS = 24 * 60 * 60 * 1000;

function familyArgs(family: Family, prepared: Prepared): string[] {
  if (family === "watchdog") {
    return [
      "worker",
      family,
      "--repo",
      prepared.repoDir,
      "--state-dir",
      path.join(prepared.repoDir, ".devboard", ".tmp", "watchdog"),
      "--owner-state-dir",
      prepared.stateDir,
    ];
  }
  return ["worker", family, "--repo", prepared.repoDir, "--state-dir", prepared.stateDir];
}

/** One short warm-up: the worker publishes its state, then leaves cleanly. */
export async function warmUp(family: Family, prepared: Prepared): Promise<void> {
  const log = path.join(tmpDir, `warmup-${family}.log`);
  const child = spawn(binary, familyArgs(family, prepared), {
    cwd: prepared.repoDir,
    env: workerEnvironment(prepared),
    stdio: ["ignore", "ignore", "pipe"],
  });
  let stderr = "";
  child.stderr?.on("data", (chunk: Buffer) => {
    stderr += chunk.toString();
  });
  const root = familyRuntimeRoot(family, prepared);
  let published = false;
  let waitError: unknown = null;
  try {
    // `killed` only reports that `kill()` ran, so the wait ends on the child's
    // real end: a worker that exits before publishing published nothing.
    await waitFor(
      `${family} to publish state`,
      () => jsonFiles(root).length > 0 || child.exitCode !== null || child.signalCode !== null,
      10_000,
    );
    published = jsonFiles(root).length > 0;
    // Let the immediate cycle start and record its outcome, whatever it is.
    await sleep(1_500);
  } catch (error) {
    waitError = error;
  } finally {
    child.kill("SIGTERM");
    const { promise, resolve } = Promise.withResolvers<void>();
    child.once("exit", () => resolve());
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      resolve();
    }, 10_000);
    await promise;
    clearTimeout(timer);
  }
  writeFileSync(log, stderr);
  if (!published) {
    const reason = waitError === null ? "" : `: ${String(waitError)}`;
    throw new Error(
      `${family} published no runtime state under ${root}; its warm-up log is ${log}${reason}`,
    );
  }
}

function settle(value: unknown, now: string, later: string): unknown {
  if (Array.isArray(value)) return value.map((entry) => settle(entry, now, later));
  if (value === null || typeof value !== "object") return value;
  const record = value as Record<string, unknown>;
  for (const key of Object.keys(record)) {
    if (key === "lastError" || key === "notice" || key === "error") {
      record[key] = null;
      continue;
    }
    if (key === "lifecycle") {
      record[key] = "stopped";
      continue;
    }
    if (key === "enabled" || key === "stopping" || key === "draining") {
      record[key] = false;
      continue;
    }
    if (key === "sync") {
      const sync = record[key];
      if (sync !== null && typeof sync === "object") {
        record[key] = { ...(sync as Record<string, unknown>), state: "ok", at: now, error: null };
      }
      continue;
    }
    if (/^next.*At$/i.test(key)) {
      record[key] = later;
      continue;
    }
    if (/^(last|active).*At$/i.test(key) && typeof record[key] === "string") {
      record[key] = now;
      continue;
    }
    record[key] = settle(record[key], now, later);
  }
  return record;
}

/** Seeds every family far from its next cycle and clears warm-up noise. */
export function seedCadence(family: Family, prepared: Prepared): void {
  const root = familyRuntimeRoot(family, prepared);
  if (!existsSync(root)) return;
  const now = new Date().toISOString();
  const later = new Date(Date.now() + FAR_FUTURE_MS).toISOString();
  const records = jsonFiles(root).filter((file) => path.basename(file) !== "settings.json");
  for (const file of records) {
    const value = JSON.parse(readFileSync(file, "utf8")) as unknown;
    writeFileSync(file, `${JSON.stringify(settle(value, now, later), null, 2)}\n`);
  }
  const settings = { intervalMinutes: 1440, maxPerHour: null, maxPending: null };
  const directories = new Set(records.map((file) => path.dirname(file)));
  directories.add(root);
  for (const directory of directories) {
    mkdirSync(directory, { recursive: true });
    writeFileSync(path.join(directory, "settings.json"), `${JSON.stringify(settings)}\n`);
  }
}
