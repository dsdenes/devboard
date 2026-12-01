# Issues overview — running agent panel validation

- Issue: #2235. Changed surface: the Issues overview's running agent panel — the
  `.issues-agent-row` strip, the `.issues-agent-row__close` word, the `.issues-agent-summary__empty`
  state, their `DESIGN.md` entries, the A2UI structure, and the titleless-row behavior.
- Worktree: `.worktree/issue-2235`, branch `issue-2235`, cut from `origin/main` at `4bc545ac` and
  rebased onto `9d2a7eea` (upstream #2236, #2239, #2241) before landing. The check, the focused
  Issues tests, the build, and the typecheck were rerun on that base: `check` and the tests stayed
  green, the build refreshed the embedded bundle, and the typecheck reported only the same four
  pre-existing `Sidebar.test.ts` errors.
- The pack's `designmd` MCP server is not mounted in this session, so no design-kit research
  receipt was produced. No color, type, shape, or token value entered the design system; the
  change reads only existing custom properties. `DESIGN.md`'s structure check ran through the
  skill preflight; its lint step was `unverified` because no local `@google/design.md` install
  exists.

## Commands

Run from `<worktree>/.devboard` through the harness's `verification_run`:

```bash
bun install --frozen-lockfile                 # precondition, 206 packages
verification_run {"check":"check","worktree":"issue-2235"}     # svelte-check: 1841 files, 0 errors, 0 warnings
verification_run {"check":"build","worktree":"issue-2235"}     # vite build + embed-client, exit 0
verification_run {"check":"test","worktree":"issue-2235"}      # 890 pass, 0 fail, 4238 expect() calls, 118 files
verification_run {"check":"test","worktree":"issue-2235",
  "paths":["client/lib/components/IssuesWorkspaceAgentRow.test.ts"]}  # 5 pass, 0 fail
```

`verification_run {"check":"typecheck","worktree":"issue-2235"}` exits 2 with four
`TS7006` implicit-`any` errors in `client/lib/components/Sidebar.test.ts` (lines 647 and 968),
a file this change does not touch. The same four errors reproduce on the canonical checkout's
harness, so they are pre-existing and unrelated.

## Served surface

The worktree's built bundle was served by the released dashboard binary with every path under the
worktree:

```bash
GOAL_FILE=<worktree>/GOAL.md AGENT_COMMAND=true \
  <repo>/.devboard/target/release/devboard serve --port 8188 \
  --repo-dir <worktree> --adrs-dir <worktree>/adrs \
  --state-dir <worktree>/.devboard/.tmp/validation/state \
  --static-dir <worktree>/.devboard/dist
```

The fixture state lived under `<worktree>/.devboard/.tmp/validation/state/issues/<repo-key>/workers/1.69.1/`
with a matching lock under `<worktree>/.devboard/.tmp/issues/`. The fixture carried three live
agents and the operator-length titles; the waiting capture added a question to the first agent, the
titleless capture emptied the queue, and the empty capture set `agents: []`. The original fixture
was restored after the captures.

## Journeys

1. Read the list: `#2235`, title, `1.69.1 · 18m`, `Close`. The selected strip tints the whole band
   including the close word. Long titles truncate with the full title in the row tooltip.
2. Blocked agent: with a question the header renders `1 needs an answer` and that row leads its
   meta group with a `needs answer` badge; the other rows keep no badge. Removing the question
   clears both.
3. Compare time and version: every row reads one joined mono fact, `1.69.1 · 18m`; the elapsed
   tooltip names the start clock and the version tooltip names the worker.
4. Titleless read: with an empty queue the rows render `#2235` and the joined meta with no
   `Issue 2235` duplicate; the select control's accessible name is `Show issue #2235`.
5. Close: the word is always visible, transparent at rest, lifts to `foreground` under row hover,
   and takes the `error-surface`/`error` outline under its own hover or focus. The fixture's close
   action was not invoked against the live tracker.
6. Keyboard: Tab from the first select control reaches `Close`, then the next row's anchor, select,
   and close; the focused select control computes `2px solid rgb(88, 166, 255)`.

## Geometry and console

Measured in Chromium at 1440×900 over all three fixture rows: every strip is 28px tall, the close
and select controls end inside the strip's right edge, the title never overlaps the meta group, and
`scrollWidth <= clientWidth`. The panel is 465px wide at 1440 (left overview column) and 615px at
1024×720, where the two columns stack.

Zero `console.error` entries and zero failed requests during the load and the interactions.

## Screenshots

All under `.design/ux/issues-running-agents/`, captured from the served worktree build:

- `running-agents-1440-dark.png` — panel, dark, three rows.
- `running-agents-close-dark.png` — close word's own hover on the selected row.
- `running-agents-1024-dark.png` — panel at the supported floor.
- `running-agents-1440-light.png` — panel, light theme.
- `running-agents-waiting-dark.png` — header badge and `needs answer` row badge.
- `running-agents-titleless-dark.png` — no tracker title, no duplicate placeholder.
- `running-agents-empty-dark.png` — centered empty state.
- `issues-overview-1440-dark.png` — full page context.

## Not run

- Storybook: no `openui.json` component and no token changed; the strip is a page-level list style.
- The operator Playwright suite under `.devboard/e2e/`: the browser checks above ran against the
  served worktree build, which is the surface this change edits.
- No automated test asserts row geometry; the measurements above are browser measurements.
