/**
 * The dashboard the suite drives: its environment, spawn, readiness probe,
 * durable state record, and stop.
 *
 * `devboard acp-stub` answers every agent prompt, so no family needs a model.
 * The fixture runs the shipped delivery bound: the live Gitea files a report
 * well past 30 s, and the proof measures the overlay, not the forge.
 */

import { spawn, type ChildProcess } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";

import { giteaToken, giteaUrl, repository } from "./env.ts";
import type { Prepared } from "./fixture.ts";
import { binary, harnessDir, staticDir, tmpDir } from "./paths.ts";
import { escapePattern, processesMatching, stopChild } from "./processes.ts";
import { writeState, type SuiteState } from "./suite-state.ts";
import { waitFor } from "./timing.ts";

async function freePort(): Promise<number> {
  const server = net.createServer();
  const { promise, resolve, reject } = Promise.withResolvers<number>();
  server.once("error", reject);
  server.listen(0, "127.0.0.1", () => {
    const address = server.address();
    server.close(() => {
      if (address === null || typeof address === "string") {
        reject(new Error("no free port"));
      } else {
        resolve(address.port);
      }
    });
  });
  return promise;
}

export function workerEnvironment(prepared: Prepared): NodeJS.ProcessEnv {
  return {
    ...process.env,
    DEVBOARD_OPENCODE_GO_USAGE_BASE_URL: "http://127.0.0.1:1",
    PATH: `${prepared.binDir}:${process.env.PATH ?? ""}`,
    REPO_DIR: prepared.repoDir,
    STATE_DIR: prepared.stateDir,
    GOAL_FILE: prepared.goalFile,
    ADRS_DIR: prepared.adrsDir,
    AGENT_COMMAND: `${binary} acp-stub`,
    DEVBOARD_GITEA_URL: giteaUrl(),
    GITEA_TOKEN: giteaToken(),
    DEVBOARD_HARNESS_VERSION: prepared.harnessVersion,
    GIT_TERMINAL_PROMPT: "0",
  };
}

export async function startDashboard(prepared: Prepared): Promise<ChildProcess> {
  const port = await freePort();
  const env = {
    ...workerEnvironment(prepared),
    DEVBOARD_ALLOWED_HOSTS: "127.0.0.1,localhost",
    STATIC_DIR: staticDir,
  };
  const log = path.join(tmpDir, "dashboard.log");
  const child = spawn(
    binary,
    [
      "serve",
      "--port",
      String(port),
      "--repo-dir",
      prepared.repoDir,
      "--state-dir",
      prepared.stateDir,
      "--adrs-dir",
      prepared.adrsDir,
      "--static-dir",
      staticDir,
    ],
    { cwd: harnessDir, env, stdio: ["ignore", "ignore", "pipe"] },
  );
  writeFileSync(log, "");
  child.stderr?.on("data", (chunk: Buffer) => {
    appendFileSync(log, chunk);
  });
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    await waitFor(
      "the dashboard readiness probe",
      async () => {
        const response = await fetch(`${baseUrl}/ready`);
        return response.ok;
      },
      30_000,
    );
  } catch (error) {
    child.kill("SIGKILL");
    throw error;
  }
  const state: SuiteState = {
    baseUrl,
    port,
    repository: repository(),
    repoDir: prepared.repoDir,
    stateDir: prepared.stateDir,
    adrsDir: prepared.adrsDir,
    goalFile: prepared.goalFile,
    harnessVersion: prepared.harnessVersion,
    pid: child.pid ?? 0,
  };
  writeState(state);
  return child;
}

/** Stops the fixture dashboard and sweeps the workers it left behind. */
export async function stopDashboard(dashboard: ChildProcess, repoDir: string): Promise<void> {
  await stopChild(dashboard);
  const pattern = `devboard worker .*--repo ${escapePattern(repoDir)}`;
  for (const match of processesMatching(pattern)) {
    try {
      process.kill(match.pid, "SIGKILL");
    } catch {
      // Already gone.
    }
  }
}
