# Validation — Discover mode redesign

- Page: Discover mode (Overview, Glossary, term, five skill pages, Warnings, empty, active run,
  question, error) plus the shared mode rail and sidebar identity.
- Commit/branch: `discover-redesign` worktree, based on `main` at `8e66c26`.
- Command:
  - `cd .devboard && bun run build`
  - `cd .devboard && bun run check`
  - `cd .devboard && bun test`
  - `cd .devboard && bun run verify:interface`
  - validation dashboard:
    `ADRS_DIR=.tmp/validation/host/adrs REPO_DIR=.tmp/validation/host GOAL_FILE=.tmp/validation/host/GOAL.md STATIC_DIR=dist STATE_DIR=.tmp/validation/host/.state AGENT_COMMAND="bun server/fixtures/stub-agent.ts --discover" bun run server/index.ts` (port 8137), then the same server with `--discover --discover-no-exit --discover-question` for the active and question states.
- Base URL: `http://127.0.0.1:8137/` (validation fixture); the interface verifier uses its own fixture and a free port.
- Playwright source: project — `scripts/verify-interface.ts` drives headless Chromium through CDP and
  screenshots `.devboard/.tmp/interface/`; OMP's Playwright-backed `browser` tool drove the empty,
  active/question, error, light-theme, and 1024×720 states.
- Viewports: 1440×900; 1024×720 (the supported boundary). 390×844 applies to the standalone
  wireframes only; the application replaces its shell with the viewport guard below 1024×720.
- Journeys exercised:
  1. First discovery: empty → `Discover project` → published sheet (stub crawl; 2 terms, 5 skills).
  2. Orientation scan: header, freshness, Commands, Testing, Bounded contexts, Platform, Delivery,
     Stack, stack repository link.
  3. Stale re-discovery: the verifier's fixture is stale; the `stale` marker renders beside the
     title and `Re-discover` is the header action.
  4. Stop: active run → `Stop` → run region disappears, `Discover project` returns, no replacement.
  5. Glossary review: glossary → term → back; search and minimum-use filter; filtered-empty reset.
  6. Skill edit/restore: Monaco edit → dirty marker → Save → Restore (interface verifier).
  7. Question: elicited question, options, answer field (active screenshots; server tests cover
     one-answer refusal).
  8. Remote target: the interface verifier covers the active remote target, invalid URL refusal,
     clear, and the installed gate. The validation fixture showed the documented scratch-root
     refusal as the error state.
- States exercised:
  - default/published (dark and light, 1440), empty (dark and light), active run + question (dark),
    stopped, error, interrupted (verifier fixture replay), partial (`unknown` and `Not observed`
    rows), stale (verifier fixture), filtered-empty, 1024×720 single column.
- Dependent pages:
  - Goal and Flow are exercised by `verify:interface` after the rail, sidebar identity, and
    `DetailSplit` changes: mode switching, shortcut inertness, ADR table, Flow widget split,
    persistence, palette, and the 1024×720 boundary.
  - `DetailSplit` is shared with Flow; its 2px minimum buffer is covered by the Flow split drag,
    double-click reset, and keyboard resize checks.
- Screenshots (`.design/ux/discover/screenshots/`):
  - `published-overview-desktop-verify.png`, `published-glossary-desktop-verify.png`,
    `published-term-desktop-verify.png`, `published-skill-desktop-verify.png` — interface verifier,
    current build.
  - `published-desktop-dark.png`, `published-1024-dark.png`, `published-desktop-light.png`,
    `glossary-desktop-light.png`, `term-desktop-light.png`, `skill-desktop-light.png` — validation
    dashboard.
  - `empty-desktop.png` (light), `empty-desktop-dark.png`, `active-desktop-dark.png`,
    `error-desktop-dark.png`.
  - `wireframe-discover-{overview,empty,pages}-{1440,390}.png`.
- Console/network: `verify:interface` records page exceptions, `console.error`, failed requests, and
  HTTP responses ≥400 and fails when any affects the page; it passed. The OMP browser runs reported
  no page errors in the observed states.
- Findings and fixes during validation:
  - The notification region (fixed 34px above the status bar, 380px wide) covered the last control
    of a Discover page at maximum scroll. Fixed by reserving 56px at the page bottom; documented in
    `DESIGN.md` as a fixed-overlay clearance, and the remote-clear click now reaches the control.
  - `DetailSplit` let a dragged pane measure 159px because Paneforge rounds percentages down. Fixed
    with a 2px buffer above the 160px minimum.
  - A source checkout with no published artifacts never learned `remoteAvailable`, so the documented
    manual-testing strip was absent from the empty page. Fixed by replaying one `discoverState` on
    connect when the gate is open; `server/discover-remote.test.ts` now asserts the replay.
  - Mode labels are checked for overflow and containment inside their tabs at every run.
  - Duplicate information removed: the "run started/completed" notice (the header and active panel
    already say it), the warning banner above the sheet, the sidebar recent-notices list, and the
    skill count. Intentional repetitions kept: the status bar names a running Discover run while
    another mode is visible, and a skill's `edited`/`missing` state appears in navigation while the
    page header states it fully.
  - Spacing audit: Discover now uses 2/4/6/8/10/12/16/24 and 56px overlay clearance; the previous
    18px and 22px layout gaps, 10.5px/11.5px/12.5px type, and 20px empty-body padding are gone.
    Fixed component geometry (180px terminal, 104px fact labels, 200–600px sidebar, 160px split
    minimum) is documented in `DESIGN.md`.
  - No horizontal scroll at 1024×720 or 1440×900; no clipped card, table, or rail label.
- Not run / blocked:
  - A live-model Discover crawl and the remote GitHub smoke procedure. They need a model endpoint
    and network; the operator smoke procedure in `README.md` covers them and is not a pass gate.
  - Storybook: no new story was required because no OpenUI primitive or DTCG token changed; the
    existing `Design System/Overview` story still matches `design/tokens.json` (export diff empty).
- Verdict: pass for the structural, visual, interaction, and accessibility checks listed above;
  live-crawl behavior remains covered by the server suite and the documented operator procedure.

## Issue #228 — skill editor header

- Element: `#workspace-discover .discover-skill__panel .panel__header`.
- Change: the header is now a two-line identity block — the relative path with the skill name in
  `foreground` and `/SKILL.md` muted in `muted-foreground`, over an 11px draft line — with the
  restore and Save controls right-aligned. Save is disabled and titled while the draft matches the
  live text. The path keeps `mono` type and a full-path `title`.
- Commands: `cd .devboard && bun run build`; `cd .devboard && bun run verify:interface`.
- Fixture: the verifier's seeded host served on port 8091 with the worktree `dist`.
- States and viewports:
  - clean, 1440×900 dark — `after-228-header-1440-dark.webp`;
  - clean, 1024×720 dark — `after-228-header-1024-dark.webp`;
  - unsaved draft, 1024×720 dark — `after-228-header-dirty-1024-dark.webp`;
  - unsaved draft, 1024×720 light — `after-228-header-dirty-1024-light.webp`;
  - live file missing, 1024×720 light — `after-228-header-missing-1024-light.webp`;
  - previous header, 1024×720 dark — `before-228-header-1024-dark.webp`.
- Checks: the identity block and actions both fit the 30px header with no clipped text
  (`scrollHeight − clientHeight ≤ 1`); the path stays on one line; the state line changes
  `No unsaved changes` → `Unsaved changes` (warning) → `Live file missing` (error) as the state
  changes; Save is disabled with a reason while clean or missing and enabled while dirty; the
  restore control renders for edited and missing skills only. No console or network error appeared
  in the observed states. `verify:interface` passed, including its updated assertions for the
  draft line and the disabled Save.
- Not run: no OpenUI primitive or DTCG token changed, so no Storybook story or catalog entry was
  required.
- Verdict: pass.

## Glossary page revision (issue #2217)

- Element: `#workspace-discover > div.mode-body.discover-body` on the Glossary page
  (`data-testid="discover-panel"`, `data-tab="glossary"`). Structure and information decisions:
  `glossary-revision.md`.
- Branch: `issue-2217`, cut from `origin/main` at `ce6bbfec`.
- Environment limit: the `verification_run` MCP tool answered
  `Error: {"error": "No such file or directory (os error 2)"}` for
  `{"check": "typecheck", "worktree": "issue-2217"}` — the dashboard process has no `bun` on its
  `PATH`. Every check therefore ran with the repository's own binary,
  `.devboard/.tmp/bun/bin/bun`, from `.devboard` in the worktree. The tool's `build`, `check`, and
  `test` paths could not be used at all.
- Commands run (each its own invocation, from `.devboard` in the worktree):
  - `bun install --frozen-lockfile` — 206 packages.
  - `bun run check` — `0 ERRORS 0 WARNINGS 0 FILES_WITH_PROBLEMS`.
  - `bun run build` — client bundle rebuilt and embedded into `crates/devboard/assets`.
  - `bun run test:client` — 857 pass, 0 fail, 116 files.
  - `bun test client/lib/components/DiscoverWorkspace.test.ts` — 25 pass, 0 fail.
- Validation dashboard: the released binary served the worktree `dist` on port 8137 with
  `REPO_DIR`/`ADRS_DIR`/`GOAL_FILE` pointing at a fixture host under `.devboard/.tmp/validation/`.
  The fixture carried copies of `adrs/`, `.omp/discover/`, `AGENTS.md`, `DESIGN.md`, and the Rust
  and client sources so the usage scan produced identifiers; the fixture is its own git repository
  because the scan reads `git ls-files`. A second dashboard on the canonical checkout is refused by
  the single-dashboard guard (`another dashboard already serves /home/ds/devboard`).
- Viewports and states captured:
  - shipped page, 2101×1017 dark — `before-2217-glossary-2101-dark.webp`;
  - redesigned page, 2101×1017 dark — `after-2217-glossary-2101-dark.webp`;
  - redesigned page, 2101×1017 light — `after-2217-glossary-2101-light.webp`;
  - redesigned page, 1440×900 dark (one card per row) — `after-2217-glossary-1440-dark.webp`;
  - filtered-empty after a search with no match — `after-2217-glossary-filtered-empty.webp`.
- Measurements, 2101×1017 (1.25 device scale):
  - shipped: table 1702px, definition column 1148px, usage a 240px column at the right edge,
    filter search capped at 240px inside a 1704px toolbar, context panels 24px apart;
  - redesigned: page capped at 1560px, two cards of 772px per row, definition column 412px of
    which the text measures 396px, score track 90px filled in proportion (88 → 78px), context
    cards 12px apart, one card per row at 1440×900 (definition 467px), no horizontal overflow at
    either width.
- States exercised in the browser: published glossary, 54 rows over 6 contexts, 33 rows with usage
  chips, at most 3 chips plus a `+N` marker per row; search with no match; light theme; one-column
  layout. Empty, termless, all-invalidated, and unscored states keep their shipped markup and copy
  and are covered by `DiscoverWorkspace.test.ts` instead of a browser run, because the fixture
  cannot publish an unscored glossary without rewriting the crawl's artifacts.
- Console and network: no page error and no failed request during the final captures
  (`tab.errors()` empty after `clearConsole`).
- Findings and fixes during validation:
  - The first fixture produced no usage data: a fixture inside the checkout makes `git ls-files`
    answer with the outer repository's paths, so every read missed. Initializing the fixture as its
    own repository fixed it; the product code is unaffected.
  - Rows with eight usage identifiers grew to 126px and buried the definition under a chip wall.
    The row now names its three most-referenced identifiers and counts the rest (`+N`, full list in
    the `title`).
- Accessibility: the score number is the visible value and the track is `aria-hidden`; the `+N`
  marker carries the remaining identifiers in `title`; chips remain `code`; the toolbar keeps its
  labelled search, switch, and slider; the card headers stay `h2` inside the one `h1` page header
  that `page-identity.test.ts` enforces.
- Not run: no token, color, type, spacing, or radius value changed, so `design/tokens.json`, the
  OpenUI catalog, and Storybook stories are untouched; `designmd` research was not required because
  no design-system artifact was mutated.
- Verdict: pass.

## Agent prompt height (issue #2219)

- Element: the read-only prompt on a Discovery agent page
  (`#workspace-discover > .mode-body.discover-body > .discover-agent`, prompt
  `data-testid="discover-agent-prompt-text"`), captured on `discover-pr-style` at 2101×1017.
- Defect: the prompt wore a fixed `max-height: 420px` inside a panel that already grew to the whole
  window. At 2101×1017 the panel measured 766px while the text box stopped at 420px, leaving 346px
  of empty panel below it, and the panel could not shrink, so a short window scrolled the page.
- Fix: the panel keeps the space the other blocks leave but may now shrink (`flex: 1 1 auto`), and
  the text box fills the panel body (its cap removed). The prompt body keeps its own scroll, so the
  page never grows past the window.
- Measurements (dark, prompt 7046 characters, `before` = dashboard 1.65.2, `after` = worktree):
  - 2101×1017 before — panel 766px, text box 420px (content 2104px), document 1017/1017;
  - 2101×1017 after — panel 766px, text box 718px (content 2104px), document 1017/1017, no page
    scroll (`before-2219-prompt-2101-dark.webp`, `after-2219-prompt-2101-dark.webp`);
  - 1024×720 after — panel 469px, text box 421px, document 720/720, one horizontal scrollbar inside
    the text box for its unwrapped lines (`after-2219-prompt-1024-dark.webp`).
- Console and network: no page error and no console error on either viewport.
- Environment limit: the `verification_run` MCP tool answered
  `Error: {"error": "No such file or directory (os error 2)"}` for
  `{"check": "check", "worktree": "issue-2219"}` — the dashboard process has no `bun` on its
  `PATH`. Checks ran with the repository's own binary, `.devboard/.tmp/bun/bin/bun`, from
  `.devboard` in the worktree. The browser run served the worktree client through `bun run dev` on
  port 5199, proxying the live dashboard's REST endpoints.
- Commands run (each its own invocation, from `.devboard` in the worktree):
  - `bun install --frozen-lockfile` — 206 packages;
  - `bun run check` — `0 ERRORS 0 WARNINGS 0 FILES_WITH_PROBLEMS`;
  - `bun run build` — client bundle rebuilt and embedded into `crates/devboard/assets`;
  - `bun run test:client client/lib/components/SourceOnlyMarker.test.ts` — 5 pass, 0 fail.
- Not run: no token, color, type, spacing, or radius value changed, so `design/tokens.json`, the
  OpenUI catalog, and Storybook stories are untouched; `designmd` research was not required because
  no design-system artifact was mutated.
- Verdict: pass.

## PR Style page revision (issue #2225)

- Element: `#workspace-discover > div.mode-body.discover-body > div.scroll-column.discover-page` on
  the PR Style page (`data-testid="discover-panel"`, `data-tab="pr-style"`). Information and
  structure decisions: `pr-style-revision.md`.
- Branch: `issue-2225`, cut from `origin/main` at `1d9c2af4`.
- Environment limit: the `verification_run` MCP tool answered
  `Error: {"error": "No such file or directory (os error 2)"}` for
  `{"check": "typecheck", "worktree": "issue-2225"}` — the dashboard process has no `bun` on its
  `PATH`. Every check ran with the repository's own binary, `.devboard/.tmp/bun/bin/bun`, from
  `.devboard` in the worktree.
- Commands run (each its own invocation, from `.devboard` in the worktree):
  - `bun install --frozen-lockfile` — 206 packages;
  - `bun run check` — `0 ERRORS 0 WARNINGS 0 FILES_WITH_PROBLEMS`;
  - `bun run build` — client bundle rebuilt and embedded into `crates/devboard/assets`;
  - `bun run test:client` — 876 pass, 0 fail, 117 files;
  - `bun test client/lib/components/DiscoverPrStyle.test.ts` — 3 pass, 0 fail.
- Validation dashboard: the released binary (1.66.1) served the worktree `dist` on port 8137 with
  `REPO_DIR`, `ADRS_DIR`, `GOAL_FILE`, and `STATE_DIR` pointing at a fixture host under
  `.devboard/.tmp/validation/host-2225/`. The fixture carried a 100-request profile shaped like the
  captured one (88 primary, 12 automation, 640-line p90 ceiling, `fix` dominant, three exemplars),
  a manifest naming `prStyle`, a `GOAL.md`, and an initialized git repository.
- Measurements, 2101×1017 (1× device scale):
  - shipped: six 1704px panels stacked with 0px between them, page scroll 1451px for a 933px
    client, each distribution one 11.5px mono sentence in a 104px label + 1500px value grid;
  - redesigned: sheet capped at 1440px (420px rail, 24px gap, 996px content), 12px between cards,
    distribution track 978px, size and type bars at 136px label / 96px value tracks, page scroll
    1468px for an 860px client;
  - before 2101×1017 dark — `before-2225-pr-style-2101-dark.png`;
  - after 2101×1017 dark — `after-2225-pr-style-2101-dark.png`;
  - after 2101×1017 light — `after-2225-pr-style-2101-light.png`;
  - after scrolled to the exemplars — `after-2225-pr-style-bottom-2101-light.png`;
  - after 1024×720 dark, single column — `after-2225-pr-style-1024-dark.png`;
  - after unpublished state — `after-2225-pr-style-empty.png`;
  - after degraded state — `after-2225-pr-style-degraded.png`.
- Distribution scale: the first browser run scaled the track to `max`, which compressed a
  18–260 p25–p75 band into 13% of a 978px track because max measured 1840. The track now scales to
  p90 (640), so the same band occupies 38% and the median tick is legible; `max 1,840` remains in
  the scale line. The base-revision screenshot records the shipped page, not this intermediate.
- Spacing: `.discover-subblock:first-of-type` zeroed the margin before the Title panel's `Types`
  block because the preceding facts list is a `dl`, not a `div`; the page scopes the subblock
  margin to 12px and keeps 0 only for a true first child.
- Measurements, 1024×720: page 631px wide, 1829px scroll for a 563px client, distribution track
  609px, no horizontal overflow and no document overflow (`1024/1024`); the sheet stacks in DOM
  order Sample, Branch, Size, Title, Description, Exemplars.
- States exercised in the browser: published dark and light, 1024×720 single column, unpublished
  (manifest without `prStyle`), degraded (forge token unavailable), and scrolled bottom. The
  notification region's 56px clearance leaves the last exemplar 30px above its top edge.
- Accessibility: the page keeps one `h1`, one `h2` per card, and one `h3` per subblock; every
  `dl`/`dt`/`dd` fact pair is intact; the distribution and bar tracks are `aria-hidden` and the
  visible mono numbers state every value; the branch meter keeps its text value. No new color
  pairs were introduced; the bars and bands use the shipped `accent`, `accent-surface`, and
  `border-subtle` tokens in both themes.
- Console and network: no page error, no console error or warning, and no HTTP response ≥400 during
  the final published, empty, and degraded loads.
- Not run: a live analyzer run against a forge (the fixture carries a published profile), and no
  token, color, type, spacing, or radius value changed, so `design/tokens.json`, the OpenUI
  catalog, and Storybook stories are untouched; `designmd` research was not required because no
  design-system artifact was mutated.
- Verdict: pass.
