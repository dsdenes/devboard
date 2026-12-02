/**
 * The Playwright global setup: sequence the suite's fixture, its families, and
 * the one dashboard the suite drives, then return the teardown.
 *
 * The fixture repository is a throwaway git checkout under
 * `.devboard/.test-tmp/e2e/`. Its origin names the live Gitea repository, so
 * every family's forge read and write preflight runs against the real board.
 * Each family is warmed once before the dashboard exists and then seeded far
 * from its next cycle: the suite proves the controls, not a release, and a
 * warm-up cycle's failure would raise the very error notification the suite
 * exists to forbid. `devboard acp-stub` answers every agent prompt, so no
 * family needs a model.
 *
 * This module orders those steps only; the checkout, the family warm-up, and
 * the dashboard process each keep their own sibling module.
 */

import { mkdirSync } from "node:fs";

import { startDashboard, stopDashboard } from "./dashboard-process.ts";
import { loadDotEnv } from "./env.ts";
import { seedCadence, warmUp } from "./family-fixture.ts";
import { SUITE_FAMILIES } from "./families.ts";
import { clearFamilyRuntime } from "./family-runtime.ts";
import { prepareFixture, seedProvider } from "./fixture.ts";
import { tmpDir } from "./paths.ts";

export default async function globalSetup(): Promise<() => Promise<void>> {
  loadDotEnv();
  mkdirSync(tmpDir, { recursive: true });
  const prepared = await prepareFixture();
  seedProvider(prepared.stateDir);
  for (const family of SUITE_FAMILIES) {
    await warmUp(family, prepared);
    seedCadence(family, prepared);
    clearFamilyRuntime(family, {
      repoDir: prepared.repoDir,
      stateDir: prepared.stateDir,
    });
  }
  const dashboard = await startDashboard(prepared);
  return () => stopDashboard(dashboard, prepared.repoDir);
}
