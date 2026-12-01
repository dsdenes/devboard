/**
 * The durable record of the one dashboard the suite started.
 */

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

import { statePath, tmpDir } from "./paths.ts";

export interface SuiteState {
  baseUrl: string;
  port: number;
  repository: string;
  repoDir: string;
  stateDir: string;
  adrsDir: string;
  goalFile: string;
  harnessVersion: string;
  pid: number;
}

export function readState(): SuiteState {
  return JSON.parse(readFileSync(statePath, "utf8")) as SuiteState;
}

export function writeState(state: SuiteState): void {
  mkdirSync(tmpDir, { recursive: true });
  writeFileSync(statePath, `${JSON.stringify(state, null, 2)}\n`);
}
