/**
 * The Delivery mode switch on the real surface.
 *
 * One built dashboard is started against a host fixture — a checkout with no
 * harness source manifest — so the group is enabled. The spec proves the group
 * order above Background agents, the one switch row with both mode names around
 * the track, both flips (pointer to pull request and keyboard back to merge), the
 * computed track and thumb states for each mode, both labels un-clipped at a
 * 1024×720 viewport with the default 300px sidebar, both transient save notes,
 * the server's persisted mode after each save, and that each mode survives a load.
 * The disabled harness-source checkout is covered by the client suite.
 *
 * The fixture dashboard is stopped on a bound, so a dashboard that crashed or
 * was killed before teardown ends the spec at its own assertion instead of a
 * timeout; its stderr names the cause in the `.tmp/e2e` log and, when it died
 * early, in the spec's own output.
 */

import { spawn, type ChildProcess } from "node:child_process";
import { appendFileSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";

import { expect, test, type Page } from "@playwright/test";

import { binary, harnessDir, scratchRoot, staticDir, tmpDir } from "./paths.ts";
import { stopChild } from "./processes.ts";

const HOST_ROOT = path.join(scratchRoot, "delivery-host");
const DASHBOARD_LOG = path.join(tmpDir, "delivery-mode-dashboard.log");
/** The stderr kept in memory to name a dashboard that died before teardown. */
const STDERR_TAIL_BYTES = 4096;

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

async function waitForReady(baseUrl: string): Promise<void> {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${baseUrl}/ready`, { cache: "no-store" });
      if (response.ok) return;
    } catch {
      // The server has not bound yet.
    }
    const { promise, resolve } = Promise.withResolvers<void>();
    setTimeout(resolve, 100);
    await promise;
  }
  throw new Error(`the fixture dashboard at ${baseUrl} never became ready`);
}

/** One dashboard over a host fixture; the harness manifest is absent. */
async function startHost(): Promise<{
  child: ChildProcess;
  baseUrl: string;
  stderr: () => string;
}> {
  rmSync(HOST_ROOT, { recursive: true, force: true });
  const repo = path.join(HOST_ROOT, "repo");
  const state = path.join(HOST_ROOT, "state");
  const adrs = path.join(repo, "adrs");
  mkdirSync(adrs, { recursive: true });
  mkdirSync(state, { recursive: true });
  mkdirSync(tmpDir, { recursive: true });
  writeFileSync(DASHBOARD_LOG, "");
  writeFileSync(path.join(repo, "GOAL.md"), "# Host goal\n\nA fixture.\n");
  writeFileSync(path.join(repo, "tracked.txt"), "original\n");
  const port = await freePort();
  const child = spawn(
    binary,
    [
      "serve",
      "--port",
      String(port),
      "--repo-dir",
      repo,
      "--state-dir",
      state,
      "--adrs-dir",
      adrs,
      "--static-dir",
      staticDir,
    ],
    {
      cwd: harnessDir,
      env: { ...process.env, HOST: "127.0.0.1", DEVBOARD_ALLOWED_HOSTS: "127.0.0.1,localhost" },
      stdio: ["ignore", "ignore", "pipe"],
    },
  );
  let stderr = "";
  child.stderr?.on("data", (chunk: Buffer) => {
    appendFileSync(DASHBOARD_LOG, chunk);
    stderr = (stderr + chunk.toString("utf8")).slice(-STDERR_TAIL_BYTES);
  });
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    await waitForReady(baseUrl);
  } catch (error) {
    // A dashboard that never became ready would otherwise outlive the spec.
    await stopChild(child);
    rmSync(HOST_ROOT, { recursive: true, force: true });
    throw error;
  }
  return { child, baseUrl, stderr: () => stderr };
}

async function open(page: Page, baseUrl: string): Promise<void> {
  await page.goto(`${baseUrl}/`);
  await expect(page.locator('[data-testid="app-shell"]')).toBeVisible({ timeout: 30_000 });
  await page.locator('[data-testid="mode-devboard"]').click();
}

async function serverMode(baseUrl: string): Promise<unknown> {
  const response = await fetch(`${baseUrl}/project`, {
    cache: "no-store",
    headers: { accept: "application/json" },
  });
  const body = (await response.json()) as {
    frames?: Array<Record<string, unknown>>;
    deliveryMode?: unknown;
  };
  if (Array.isArray(body.frames)) {
    return body.frames.find((frame) => frame.type === "project")?.deliveryMode;
  }
  return body.deliveryMode;
}

function toggle(page: Page) {
  return page.locator('[data-testid="delivery-mode-toggle"]');
}

function feedback(page: Page) {
  return page.locator('[data-testid="save-feedback"][data-scope="delivery.mode"]');
}

/** The switch's rendered state: the track's fill and the thumb's offset. */
async function switchStyle(page: Page): Promise<{ track: string; thumbLeft: string }> {
  return page.evaluate(() => {
    const track = document.querySelector('[data-testid="delivery-mode-track"]');
    const thumb = document.querySelector('[data-testid="delivery-mode-thumb"]');
    if (track === null || thumb === null) throw new Error("the switch has no track or thumb");
    return {
      track: getComputedStyle(track).backgroundColor,
      thumbLeft: getComputedStyle(thumb).left,
    };
  });
}

/** Every option label is fully visible: no ellipsis at the sidebar's default width. */
async function expectLabelsUnclipped(page: Page): Promise<void> {
  const metrics = await page
    .locator(
      '[data-testid="delivery-mode-merge-label"], [data-testid="delivery-mode-pull-request-label"]',
    )
    .evaluateAll((nodes) =>
      nodes.map((node) => ({
        text: node.textContent?.trim() ?? "",
        scrollWidth: node.scrollWidth,
        clientWidth: node.clientWidth,
      })),
    );
  expect(metrics.map((entry) => entry.text)).toEqual(["Merge to main", "Open pull request"]);
  for (const entry of metrics) {
    expect(entry.clientWidth).toBeGreaterThan(0);
    expect(entry.scrollWidth).toBeLessThanOrEqual(entry.clientWidth);
  }
}

test("the Delivery mode switch flips both ways and persists", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 720 });
  const { child, baseUrl, stderr } = await startHost();
  try {
    await open(page, baseUrl);
    const group = page.locator('[data-testid="sidebar-delivery-mode"]');
    await expect(group).toBeVisible();
    await expect(group.locator(".sidebar-group__title")).toHaveText("Delivery mode");

    // One control, no per-mode rows.
    await expect(toggle(page)).toHaveCount(1);
    await expect(page.locator('[data-testid="delivery-mode-merge"]')).toHaveCount(0);
    await expect(page.locator('[data-testid="delivery-mode-pull-request"]')).toHaveCount(0);

    const order = await page.evaluate(() =>
      [...document.querySelectorAll(".sidebar-group")].map((entry) =>
        entry.getAttribute("aria-label"),
      ),
    );
    const index = order.indexOf("Delivery mode");
    expect(index).toBeGreaterThanOrEqual(0);
    expect(order[index + 1]).toBe("Background agents");

    // Both options are visible at rest, with the track between them.
    const control = toggle(page);
    await expect(control).toHaveAttribute("role", "switch");
    await expect(control).toHaveAttribute("aria-checked", "false");
    await expect(control).toHaveAttribute("data-mode", "merge");
    await expect(control).toHaveAccessibleName("Delivery mode: Merge to main");
    await expect(control).toHaveAttribute("title", "Switch to Open pull request");
    await expect(control.locator('[data-testid="delivery-mode-merge-label"]')).toHaveText(
      "Merge to main",
    );
    await expect(
      control.locator('[data-testid="delivery-mode-pull-request-label"]'),
    ).toHaveText("Open pull request");
    expect(
      await control.evaluate((node) =>
        [...node.children].map((child) => child.getAttribute("data-testid")),
      ),
    ).toEqual([
      "delivery-mode-merge-label",
      "delivery-mode-track",
      "delivery-mode-pull-request-label",
    ]);
    await expect(control.locator('[data-testid="delivery-mode-merge-label"]')).toHaveAttribute(
      "data-active",
      "true",
    );
    await expect(
      control.locator('[data-testid="delivery-mode-pull-request-label"]'),
    ).toHaveAttribute("data-active", "false");
    await expect(control.locator('[data-testid="delivery-mode-track"]')).toHaveCount(1);
    await expect(control.locator('[data-testid="delivery-mode-thumb"]')).toHaveCount(1);
    await expect(feedback(page)).toHaveCount(0);
    await expect(page.locator('[data-testid="delivery-mode-saving"]')).toHaveCount(0);
    await expectLabelsUnclipped(page);
    const mergeStyle = await switchStyle(page);

    // Pointer flip to pull request, confirmed by the server and the note.
    await control.click();
    await expect(control).toHaveAttribute("data-mode", "pull-request");
    await expect(control).toHaveAttribute("aria-checked", "true");
    await expect(control).toHaveAccessibleName("Delivery mode: Open pull request");
    await expect(control).toHaveAttribute("title", "Switch to Merge to main");
    await expect(
      control.locator('[data-testid="delivery-mode-pull-request-label"]'),
    ).toHaveAttribute("data-active", "true");
    await expect(control.locator('[data-testid="delivery-mode-merge-label"]')).toHaveAttribute(
      "data-active",
      "false",
    );
    const saved = feedback(page);
    await expect(saved).toBeVisible();
    await expect(saved).toHaveAttribute("role", "status");
    await expect(saved).toHaveAttribute("aria-live", "polite");
    await expect(saved.locator(".save-feedback__icon svg")).toHaveCount(1);
    await expect(saved).toHaveText("Delivery mode saved: Open pull request.");
    await expectLabelsUnclipped(page);
    await expect.poll(() => serverMode(baseUrl), { timeout: 20_000 }).toBe("pull-request");

    // The rendered state changed, not only the typed one.
    await page.waitForTimeout(200);
    const pullStyle = await switchStyle(page);
    expect(pullStyle.track).not.toBe(mergeStyle.track);
    expect(pullStyle.thumbLeft).not.toBe(mergeStyle.thumbLeft);

    await expect(saved).toBeHidden({ timeout: 5_000 });

    // Pull request survives a reload, with no stale confirmation.
    await page.reload();
    await expect(page.locator('[data-testid="app-shell"]')).toBeVisible({ timeout: 30_000 });
    await page.locator('[data-testid="mode-devboard"]').click();
    const reloaded = toggle(page);
    await expect(reloaded).toHaveAttribute("data-mode", "pull-request");
    await expect(reloaded).toHaveAttribute("aria-checked", "true");
    await expect(reloaded).toHaveAccessibleName("Delivery mode: Open pull request");
    await expect(page.locator('[data-testid="save-feedback"]')).toHaveCount(0);
    expect(await serverMode(baseUrl)).toBe("pull-request");

    // Keyboard flip back to merge.
    await reloaded.focus();
    await page.keyboard.press("Enter");
    await expect(reloaded).toHaveAttribute("data-mode", "merge");
    await expect(reloaded).toHaveAttribute("aria-checked", "false");
    await expect(reloaded).toHaveAccessibleName("Delivery mode: Merge to main");
    const back = feedback(page);
    await expect(back).toBeVisible();
    await expect(back).toHaveText("Delivery mode saved: Merge to main.");
    await expect.poll(() => serverMode(baseUrl), { timeout: 20_000 }).toBe("merge");
    await expect(back).toBeHidden({ timeout: 5_000 });

    // Merge survives a reload too.
    await page.reload();
    await expect(page.locator('[data-testid="app-shell"]')).toBeVisible({ timeout: 30_000 });
    await page.locator('[data-testid="mode-devboard"]').click();
    await expect(toggle(page)).toHaveAttribute("data-mode", "merge");
    await expect(toggle(page)).toHaveAttribute("aria-checked", "false");
    expect(await serverMode(baseUrl)).toBe("merge");
  } finally {
    // A dashboard that died before teardown already emitted `exit`; waiting
    // for another one would hang to the test timeout, so stopChild returns at
    // once and the captured stderr names why it died.
    const exited = child.exitCode !== null || child.signalCode !== null;
    await stopChild(child);
    if (exited) {
      const cause =
        child.exitCode !== null ? `code ${child.exitCode}` : `signal ${child.signalCode}`;
      process.stderr.write(
        `the fixture dashboard exited before teardown (${cause}); its stderr:\n${stderr()}\n`,
      );
    }
    rmSync(HOST_ROOT, { recursive: true, force: true });
  }
});
