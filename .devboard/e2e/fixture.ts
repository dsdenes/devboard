/**
 * The throwaway checkout every family runs against.
 *
 * The fixture repository is a throwaway git checkout under
 * `.devboard/.test-tmp/e2e/`. Its origin names the live Gitea repository, so
 * every family's forge read and write preflight runs against the real board.
 * This module owns that checkout, its git history, the stub commands on its
 * `PATH`, and the one deterministic provider credential document.
 */

import { spawn } from "node:child_process";
import { cpSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";

import { giteaUrl, repository } from "./env.ts";
import { binary, scratchRoot, tmpDir } from "./paths.ts";

export interface Prepared {
  repoDir: string;
  stateDir: string;
  adrsDir: string;
  goalFile: string;
  binDir: string;
  harnessVersion: string;
}

function git(cwd: string, args: string[]): void {
  const result = spawn("git", ["-c", "user.name=Suite Fixture", "-c", "user.email=suite@example.test", ...args], {
    cwd,
    stdio: ["ignore", "ignore", "pipe"],
  });
  let stderr = "";
  result.stderr?.on("data", (chunk: Buffer) => {
    stderr += chunk.toString();
  });
  const { promise, resolve, reject } = Promise.withResolvers<void>();
  result.once("error", reject);
  result.once("exit", (code) => {
    if (code === 0) resolve();
    else reject(new Error(`git ${args.join(" ")} failed: ${stderr.trim()}`));
  });
  return promise;
}

/**
 * The version one devboard binary prints.
 *
 * A spawn that cannot start the binary emits `error` and `close`, never
 * `exit`, so the probe settles on both: an unbuilt checkout or a typo'd
 * `E2E_DEVBOARD_BIN` rejects with the path that could not run instead of
 * hanging the suite before its first spec.
 */
export async function harnessVersionOf(bin: string): Promise<string> {
  const version = spawn(bin, ["version"], { stdio: ["ignore", "pipe", "ignore"] });
  let text = "";
  version.stdout?.on("data", (chunk: Buffer) => {
    text += chunk.toString();
  });
  const { promise, resolve, reject } = Promise.withResolvers<void>();
  version.once("error", (error: Error) => {
    reject(new Error(`the suite's devboard binary could not be run: ${bin}: ${error.message}`));
  });
  version.once("close", (code) => {
    if (code === 0) resolve();
    else reject(new Error(`devboard version failed: ${bin}: exited ${code}`));
  });
  await promise;
  return text.trim().split(/\s+/).pop() ?? "unknown";
}

export async function prepareFixture(): Promise<Prepared> {
  rmSync(scratchRoot, { recursive: true, force: true });
  mkdirSync(path.join(scratchRoot, "bin"), { recursive: true });
  mkdirSync(tmpDir, { recursive: true });

  const repoDir = path.join(scratchRoot, "repo");
  cpSync(path.join(import.meta.dirname, "fixtures", "repo"), repoDir, { recursive: true });
  const binDir = path.join(scratchRoot, "bin");
  writeFileSync(path.join(binDir, "omp"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
  writeFileSync(path.join(binDir, "npm"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
  // A forge CLI on this fixture's Gitea origin is a defect. Record every
  // invocation and refuse it, so a stray `gh`/`glab` both proves itself and
  // cannot answer from the operator's credential.
  for (const [name, log] of [
    ["gh", path.join(scratchRoot, "forge-gh.log")],
    ["glab", path.join(scratchRoot, "forge-glab.log")],
  ] as const) {
    writeFileSync(log, "");
    writeFileSync(
      path.join(binDir, name),
      `#!/bin/sh\nprintf '%s\\n' "$*" >> '${log}'\nexit 1\n`,
      { mode: 0o755 },
    );
  }

  await git(repoDir, ["init", "-q"]);
  await git(repoDir, ["add", "-A"]);
  await git(repoDir, ["commit", "-q", "-m", "fixture: operator suite"]);
  await git(repoDir, ["remote", "add", "origin", `${giteaUrl()}/${repository()}.git`]);

  const stateDir = path.join(repoDir, ".devboard", ".tmp", "state");
  mkdirSync(stateDir, { recursive: true });
  const adrsDir = path.join(repoDir, "adrs");
  const goalFile = path.join(repoDir, "GOAL.md");
  const harnessVersion = await harnessVersionOf(binary);
  return { repoDir, stateDir, adrsDir, goalFile, binDir, harnessVersion };
}

/** One deterministic provider so every family can spawn its stub peer. */
export function seedProvider(stateDir: string): void {
  const directory = path.join(stateDir, "providers");
  mkdirSync(directory, { recursive: true });
  const now = new Date().toISOString();
  const credentials = {
    version: 1,
    subscriptions: [
      {
        id: "operator-suite",
        provider: "opencode-go",
        label: "Operator suite",
        key: "suite-key-000000000000",
        enabled: true,
        createdAt: now,
        updatedAt: now,
      },
    ],
  };
  writeFileSync(path.join(directory, "credentials.json"), `${JSON.stringify(credentials)}\n`);
}
