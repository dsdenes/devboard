# Delivery mode labels — validation

Date: 2026-12-02. Worktree: `.worktree/issue-2333`. Bundle: worktree `bun run build`
(`dist/` + `crates/devboard/assets`). Server: `devboard serve` over the spec's host
fixture (no harness source manifest), viewport 1024×720, default 300px sidebar.

## Commands and results

| Command | Result |
|---|---|
| `bunx svelte-check --tsconfig ./tsconfig.json` | pass, 1866 files, 0 errors |
| `bun run test -- client/lib/components/Sidebar.test.ts client/lib/delivery.test.ts` | pass, 41 tests |
| `bun run build` | pass, `dist` + `crates/devboard/assets` refreshed |
| `bunx playwright test --config e2e/playwright.config.ts e2e/delivery-mode.e2e.ts` | pass |

The Playwright spec drives the built dashboard: both names visible, DOM order
`merge label → track → pull-request label`, active marking per mode, pointer flip
to pull request and keyboard flip back to merge, computed track/thumb states,
both labels unclipped at 1024×720, both transient save notes, `/project` state
after each save, and both modes after a reload. A first spec run clicked the row
without a dispatch; the probe and two later runs dispatched and persisted, so the
run is recorded as previously flaky, not as a code failure.

## States checked

- merge at rest; pull request at rest (after pointer and keyboard flips).
- saving line; transient saved note; refusal restore and message (client suite);
  disabled harness-source checkout and availability reason (client suite).
- Long label: both names ellipsize under a narrower row; at the default width
  `scrollWidth ≤ clientWidth` for each.

## Gaps

- No screenshot or video was retained (the suite keeps traces only on failure);
  the browser evidence is the assertions above.
- Mobile viewport: not applicable, the sidebar is a desktop shell surface.
- `designmd` MCP research: **not run**, no `designmd` MCP server was mounted. The
  design system was updated from `DESIGN.md`, `openui.json`, and the shipped
  primitives only; no design kit was introduced.
