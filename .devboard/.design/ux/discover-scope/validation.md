# Validation — Discover scope strip

- Page: Discover mode → Overview (and every read-only Discover page), the first region of
  `#workspace-discover`.
- Branch: `issue-2222`, cut from `origin/main` at `78a1a011`.
- Package root: `.devboard/` in the worktree `.worktree/issue-2222`; `bun install
  --frozen-lockfile` ran once against the committed lockfile.
- Playwright source: OMP browser (headless WebKit) for the Step 3 wireframe; the product page was
  not rendered (see *Not run*).

## Wireframe (Step 3)

- File: `.devboard/.design/a2ui/discover-scope.wireframe.html`.
- Messages: `.devboard/.design/a2ui/discover-scope.a2ui.jsonl` (A2UI v0.9.1 basic catalog).
- Rendered at 1440×900 and 390×844:
  `.devboard/.design/ux/discover-scope/wireframe-1440.png` and
  `.devboard/.design/ux/discover-scope/wireframe-390.png`.
- Overflow: `scrollWidth === clientWidth` at both viewports (1440/1440, 390/390). No horizontal
  scroll, no clipped row, the primary action (selecting a row) visible without scrolling.
- Structure matches the A2UI stream: `region_header` (title + marker), `region_scopes` (served
  row, two saved rows, one `Active` word), `region_add` (field label, input, `Save URL`).
- The wireframe imports no production component, CSS variable, brand font, or script.

## Product checks run

| Check | Command | Result |
|---|---|---|
| Client unit suite (all files) | `bun run test:client` from the worktree `.devboard` | 872 pass, 0 fail |
| Touched suites | `bun run test:client client/lib/components/DiscoverOverview.test.ts client/lib/components/DiscoverWorkspace.test.ts client/lib/components/SourceOnlyMarker.test.ts` | 67 pass, 0 fail |
| Client typecheck (svelte-check) | `bun run check` | 0 errors, 0 warnings, 1838 files |
| Raw typecheck | `bunx tsc --noEmit` | 4 pre-existing errors in `client/lib/components/Sidebar.test.ts` (570, 891); the same 4 reproduce in the unmodified integration checkout, so the change introduces none |
| Client build | `bun run build` | vite build OK; `crates/devboard/assets` refreshed from `dist` |
| Rust format | `verification_run {"check":"rust:fmt","worktree":"issue-2222"}` | exit 0 |
| Typecheck via `verification_run` | `{"check":"typecheck","worktree":"issue-2222"}` | tool error, verbatim: `No such file or directory (os error 2)` — the server finds no `bun`/`bunx` on its own `PATH`; the check was run in the worktree shell instead (rows above) |

The `verification_run` bun entry points fail on this host for the same reason; every client check
above ran from the worktree with the repository's own bun at
`.devboard/.tmp/bun/bin/bun` (inside the repo root, 1.4.4).

## Assertions the component suite covers

`client/lib/components/DiscoverOverview.test.ts` and `DiscoverWorkspace.test.ts` render the real
`DiscoverWorkspace`:

- the strip names the scope exactly once per state: the active row on the Overview
  (`the scope strip names the target on every page and edits it only on Overview`), the mono line
  on every read-only page and on a served checkout
  (`a served checkout names its project and shows no manual-target controls`);
- the active saved row carries `data-active="true"`, the URL in `data-url`, and
  `aria-current="true"`, and is the only active row
  (`an in-flight clone keeps the active row and names the clone`);
- one press on a saved row sends exactly one `switchDiscoverRemote`
  (`choosing another saved target sends one switch frame with that URL`);
- one press on the served row sends exactly one `clearDiscoverRemote` and clears the draft
  (`the strip's Clear sends one clear frame`);
- each `Remove` sends exactly one `removeDiscoverRemote` naming its own URL
  (`one row's Remove sends one frame naming that row's URL alone`);
- a refused scope change disables every switch row and the clear control with the concrete
  `title` (`Run all disables the remote strip's switch, remove, and clear`);
- accessibility names: the field is `GitHub repository URL`, the panel is `Discover scope`, a row
  button's name is `Switch to <url>` and contains its visible URL, the served row's name names the
  served checkout (`the scope strip names its field, its scope, and each row's action`);
- the header keeps the one source-only marker after the title and carries no saved count
  (`the scope strip marks its header once and carries no saved count`);
- a refused save keeps the typed URL and raises no false ceiling
  (`a refused remote submission keeps the typed URL and never claims no answer`).

## Duplicate information

- The active URL appears once: in the active row (Overview) or the scope line (read-only, or no
  saved row to state it). The dropdown that repeated it is removed.
- `Active` appears exactly once, on the current row.
- The saved count is removed: the rows it counted are always in the same panel.
- The `Saved target` header badge and the toolbar label are removed; the served row states the
  other kind in words.

## Spacing audit against `DESIGN.md`

- 8px default rhythm: panel body rows gap 8px, list row gap 8px, panel body padding 8px.
- 4px between the field label and its row; 6px inside the form row.
- Row padding `0 10px 0 0` and the select button's 10px leading pad follow the shipped dense-row
  grammar (issues-agent-row uses 6px 10px; this row is 28px tall with 10px horizontal).
- 28px rows and controls, 24px `sm` remove control, 4px radius on the list and form controls,
  2px accent inset edge: all documented component geometry.
- No literal color, shadow, gradient, or animation.

## Dependent pages

`DiscoverScopeStrip` renders on every Discover page through `DiscoverWorkspace`; the workspace
suite iterates Overview, Glossary, PR Style, PR Comment Knowledge, Warnings, an agent page, and a
skill page. The read-only pages keep one scope line and no control.

## Findings

- The wireframe's served row is shown active while saved rows follow; the product marks the served
  row active only while no saved target is active. Structure and order are identical.
- No production CSS carries the removed selectors (`.discover-scope__footer`,
  `.discover-remote__toolbar`, `.discover-remote__select`, `.discover-remote__item--active`).

## Not run / blocked

The product page was not rendered in a browser. The repository forbids starting, killing, or
relaunching a dashboard by hand (`AGENTS.md`), and a UI check against a bundle older than the
changed source is not a passing verification: the live dashboard serves the pre-change
integration checkout, and the changed bundle reaches it only after the Release Train publishes and
the source refresh replaces the process. The visual claims above rest on the wireframe and the DOM
assertions; the product page's pixel state is unverified.

## Verdict

partial — every automated check passes and the wireframe renders clean at both viewports; the
product page has no browser evidence in this run, for the reason above.
