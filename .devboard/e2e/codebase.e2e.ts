import { expect, test } from "@playwright/test";

import { openDashboard } from "./dashboard.ts";

const AGENT_IDS = [
  "sheet",
  "discover-testing-strategy",
  "discover-naming-conventions",
  "discover-coding-conventions",
  "discover-architecture-boundaries",
  "discover-glossary",
  "discover-pr-style",
  "discover-pr-knowledge",
];

test("the Codebase mode names Codebase and lists its agents and setup steps", async ({ page }) => {
  await openDashboard(page);

  const rail = page.locator('[data-testid="mode-codebase"]');
  await expect(rail).toHaveAttribute("aria-label", /^Codebase\b/);
  await rail.click();

  const sidebar = page.locator('[data-testid="sidebar"]');
  await expect(sidebar).toHaveAttribute("aria-label", "Codebase sidebar");
  await expect(page.locator('[data-testid="codebase-panel"][data-tab="overview"]')).toBeVisible();

  const widgets = page.locator('[data-testid="codebase-agent-widget"]');
  await expect(widgets).toHaveCount(AGENT_IDS.length);
  const ids = await widgets.evaluateAll((elements) =>
    elements.map((element) => element.getAttribute("data-agent")),
  );
  expect(ids).toEqual(AGENT_IDS);

  const setup = page.locator('[data-testid="codebase-setup"]');
  await expect(setup).toBeVisible();
  await expect(page.locator('[data-testid="codebase-setup-step"]')).toHaveCount(2);
  await expect(page.locator('[data-testid="codebase-setup-running"]')).toHaveCount(0);
  const agents = page.locator('[data-testid="codebase-agent-tab"]');
  await expect(agents).toHaveCount(AGENT_IDS.length);
});
