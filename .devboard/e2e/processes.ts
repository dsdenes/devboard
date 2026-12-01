/**
 * How the suite finds, signals, and observes the processes it drives.
 */

import { execFileSync, type ChildProcess } from "node:child_process";

import { harnessDir } from "./paths.ts";

/** Runs one command and returns its trimmed stdout. */
export function run(command: string, args: string[], cwd = harnessDir): string {
  return execFileSync(command, args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

export interface ProcessMatch {
  pid: number;
  command: string;
}

/** Every process whose full command line matches the regular expression. */
export function processesMatching(pattern: string): ProcessMatch[] {
  // A pattern that starts with `-` would be read as a pgrep option.
  const safe = pattern.startsWith("-") ? `.*${pattern}` : pattern;
  let output = "";
  try {
    output = execFileSync("pgrep", ["-af", safe], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
  } catch {
    return [];
  }
  return output
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0)
    .map((line) => {
      const split = line.indexOf(" ");
      return {
        pid: Number.parseInt(line.slice(0, split), 10),
        command: line.slice(split + 1),
      };
    })
    .filter((match) => Number.isFinite(match.pid) && match.pid !== process.pid);
}

export function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/**
 * Stops one fixture dashboard on a bound.
 *
 * A child that already exited — a panic, an OOM kill, a process that died
 * before teardown — resolves at once: its `exit` event fired before any
 * listener existed, so waiting on it would hang until the test timeout. The
 * `exit` listener is attached before the signal so an exit during the wait is
 * observed, and a child that ignores SIGTERM is escalated to SIGKILL on the
 * deadline.
 */
export function stopChild(child: ChildProcess, timeoutMs = 15_000): Promise<void> {
  const { promise, resolve } = Promise.withResolvers<void>();
  if (child.exitCode !== null || child.signalCode !== null) {
    resolve();
    return promise;
  }
  child.once("exit", () => resolve());
  child.kill("SIGTERM");
  const timer = setTimeout(() => {
    child.kill("SIGKILL");
    resolve();
  }, timeoutMs);
  timer.unref();
  return promise;
}

/** A URL-safe regular expression for one literal process argument. */
export function escapePattern(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
