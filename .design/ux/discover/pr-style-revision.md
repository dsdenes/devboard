# Discover PR Style — redesign revision (issue #2225)

This revision covers one element: the page under
`#workspace-discover > div.mode-body.discover-body > div.scroll-column.discover-page` on the PR
Style page (`data-testid="discover-panel"`, `data-tab="pr-style"`). The mode's page inventory,
journeys, and shell decisions stay as `brief.md`, `content-inventory.md`, `significance.md`, and
`structure.md` record them; this file records the PR Style page's own evidence, information
decisions, and structure after the redesign.

## Page identity

- Route: `/` → Discover mode → PR Style (`data-testid="discover-panel"`, `data-tab="pr-style"`).
- Title: PR Style. Subtitle: the sample size and merged window.
- Entry points: the sidebar's PR Style entry, the command palette's PR Style focus, and the PR
  Style agent's own page.
- Roles/auth: none. The dashboard has no accounts; the page is read-only.

## Primary goal

Understand how this repository writes merged pull requests — their size, title, description, and
branch norms — so the operator can judge whether the analyzer's profile is trustworthy and can
write the next pull request in the same shape. Success signal: the operator names the repo's
median size, dominant title type, and description pattern without reading a wall of facts.

## Arrival context

The operator arrives after the PR Style agent published a profile, or opens Discover to review a
previous publication. They know the repository; they do not know the measured norms. The page is
scanned for outliers and conventions, not read top to bottom. The sample is large (100 merged pull
requests in the captured profile) and every number is a measured aggregate.

## Journeys

1. **Scan the sample's norms.** Trigger: a published profile. Steps: read the header scope, then
   the size tracks, title types, description stats, and branch coverage. Success: the operator can
   state the typical size and title shape. Failure: no profile — the empty panel names the PR
   Style agent. Exit: sidebar or another Discover page.
2. **Check a distribution's tail.** Trigger: the median looks small but one large pull request
   exists. Steps: read p25/p75/p90/max beside the track. Success: the outlier is named by its
   value, not hidden by an averaged line. Failure: the analyzer measured no lines/files — the
   track is empty and the scale reads `n/a`.
3. **Learn the description shape.** Trigger: the operator is writing a description. Steps: read
   the median length, openers, headings, then the exemplars quoted verbatim. Success: the
   description carries the shape the measurement and examples agree on. Failure: the sample had
   no body — the exemplars panel states that no description was available to quote.
4. **Judge trust.** Trigger: the profile may be degraded or remote. Steps: read the degraded
   warning, repository/source/selection, primary and excluded samples, and the freshness label.
   Success: the operator knows what was measured and what was not. Exit: re-run the agent from its
   page.

## Non-goals

The page does not edit the profile, re-run the analyzer, link to individual pull requests, or
render the profile skill document. It does not recompute any number the analyzer published.

## Content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| P1 | Sample size and merged window | `facts.sample.count`, `facts.window` | 1, 4 | scope the claim | Keep | Page subtitle, stated once |
| P2 | Repository and source | `facts.project`, `facts.forge`, `facts.host` | 4 | trust the source | Keep | Sample card |
| P3 | Selection rule | `facts.selection` | 4 | know what was sampled | Keep | Sample card |
| P4 | Primary and automation counts | `facts.sample` | 4 | discount bots | Keep | Sample card |
| P5 | Line/file/additions/deletions distributions | `facts.size` | 1, 2 | choose a size | Keep, as tracks | Median plus quartiles and tail |
| P6 | Size bands | `facts.size.bands` | 1 | compare the bulk | Keep, as bars | Ranked rows |
| P7 | Size ceiling | `facts.size.ceilingLines/Files` | 1 | set a limit | Keep | Size panel subtitle |
| P8 | Conventional share and dominant type | `facts.title` | 1, 3 | title the pull request | Keep | Title panel |
| P9 | Type shares | `facts.title.types` | 1 | choose the type | Keep, as bars | Ranked rows |
| P10 | Scopes | `facts.title.scopes` | 1, 3 | scope the title | Keep, chips | Short values |
| P11 | Median title length | `facts.title.medianChars` | 3 | size the title | Keep | Title fact |
| P12 | Description length and body presence | `facts.description` | 1, 3 | size the body | Keep | Stats and subtitle |
| P13 | Openers and headings | `facts.description` | 3 | shape the body | Keep, counts | Two short lists |
| P14 | Branch work-item coverage | `facts.branch` | 1 | name the branch | Keep, with a meter | One number |
| P15 | Branch prefixes | `facts.branch.prefixes` | 1 | name the branch | Keep, chips | Short values |
| P16 | Quoted exemplars | `facts.exemplars` | 3 | copy the shape | Keep | Verbatim examples |
| P17 | Degraded reason | `facts.degraded/unavailable` | 4 | trust the profile | Keep | Warning line |
| P18 | Freshness | `freshness.discoveredAt` | 4 | age the profile | Keep | Header action |
| P19 | Mean of each distribution | `facts.size.*.mean` | — | — | Drop | No journey reads an unlabeled mean |
| P20 | Sample limit | `facts.sample.limit` | — | — | Drop | Selection states the bound in words |
| P21 | Raw profile body | `profile.body` | — | — | Drop | The skill document owns the prose |

## Significance inventory

`score = 20 × (0.35·goal + 0.25·action + 0.15·frequency + 0.15·unique + 0.10·risk)`

| ID | Information | Goal | Action | Frequency | Unique | Risk | Score | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---|---|---|
| P5 | Size distributions | 5 | 5 | 5 | 5 | 2 | 94 | P0 | Size panel, first in the content column |
| P8 | Conventional share and dominant type | 5 | 4 | 5 | 4 | 2 | 88 | P0 | Title panel header and dominant fact |
| P1 | Sample size and window | 5 | 3 | 5 | 4 | 3 | 87 | P0 | Page subtitle |
| P12 | Description length and body presence | 4 | 4 | 4 | 4 | 1 | 79 | P1 | Description stats |
| P16 | Quoted exemplars | 4 | 3 | 4 | 5 | 1 | 77 | P1 | Exemplars panel |
| P2 | Repository and source | 4 | 2 | 3 | 4 | 4 | 72 | P1 | Sample card |
| P9 | Type shares | 3 | 3 | 4 | 3 | 1 | 65 | P1 | Title bars |
| P14 | Branch work-item coverage | 3 | 3 | 3 | 4 | 1 | 63 | P1 | Branch meter |
| P6 | Size bands | 3 | 3 | 3 | 3 | 1 | 60 | P1 | Size bars |
| P7 | Size ceiling | 3 | 3 | 3 | 2 | 2 | 60 | P1 | Size panel subtitle |
| P13 | Openers and headings | 2 | 3 | 3 | 3 | 1 | 54 | P2 | Two count lists |
| P15 | Branch prefixes | 2 | 2 | 3 | 3 | 1 | 50 | P2 | Branch chips |
| P10 | Scopes | 2 | 2 | 3 | 3 | 1 | 50 | P2 | Title chips |
| P11 | Median title length | 2 | 2 | 2 | 2 | 1 | 42 | P2 | Title fact |
| P4 | Primary and automation counts | 2 | 1 | 2 | 4 | 2 | 45 | P2 | Sample card |
| P3 | Selection rule | 2 | 1 | 2 | 4 | 2 | 45 | P2 | Sample card |
| P17 | Degraded reason | 2 | 2 | 1 | 5 | 4 | 47 | P2 | Warning line |
| P18 | Freshness | 1 | 1 | 2 | 3 | 1 | 30 | P3 | Header action |
| P19 | Distribution means | 1 | 1 | 1 | 1 | 1 | 20 | Drop | Removed |
| P20 | Sample limit | 1 | 1 | 1 | 1 | 1 | 20 | Drop | Removed |
| P21 | Raw profile body | 1 | 1 | 1 | 1 | 1 | 20 | Drop | Removed |

Deduplication: the sample count and window appear once, in the page subtitle, and not again in the
Sample card. The size ceiling appears once, in the Size panel header. The conventional share
appears once, in the Title panel header; the dominant type is the fact below it.

## Measured defect of the shipped page

Live validation dashboard, 2101×1017 viewport, 1× device scale, fixture with the captured
profile's shape:

| Symptom | Measurement |
|---|---|
| Six full-width cards read as one wall | six panels of 1704px, stacked with 0px between them, 1451px of page scroll |
| Distributions are unbroken strings | each row is one 11.5px mono sentence (`median 84 · p25 18 · p75 260 · p90 640 · max 1,840`) in a 104px label + 1500px value grid |
| Size bands and title types have no scale | counts and shares are plain list lines, so the dominant band and type do not read as dominant |
| Provenance and norms share one column | repository, source, and selection consume the first 198px card; size, title, description, branch, exemplars follow as equal full-width cards |
| The page has no bounded reading measure | every facts row spans 1704px, so a short value sits at the far left and a long one runs the width |

## Structure

Regions, in order:

1. **Activity bar** — unchanged, shared with every agent page.
2. **Notice stack** — error and interrupted notices, unchanged.
3. **Page header** — `PR Style` title, the sample size and merged window as the subtitle, and the
   freshness label as the header action.
4. **Degraded warning** — unchanged in copy and severity; it sits between the header and the
   sheet.
5. **Sheet** — a two-column layout: a 320–420px facts rail and the content column, 24px apart,
   capped at 1440px, with 12px between cards in a column.
   - **Rail:** the `Sample` card (repository, source, selection, primary and automation counts)
     and the `Branch` card (work-item coverage meter, then the prefix chips).
   - **Content:** the `Size` card (four distribution tracks, then size bands as ranked bars), the
     `Title` card (dominant type, median title, types as ranked bars, scopes as chips), and the
     `Description` card (median lines and characters as stats, openers and headings as count
     lists).
6. **Exemplars** — one full-sheet-width card below the sheet, each merged description quoted
   verbatim under its pull-request number.

Why a sheet rather than six full-width cards: the rail holds provenance, which is read once; the
content column holds the norms, which are compared. The 1440px cap keeps every row inside a
reading measure instead of a 1704px line.

Why distributions are tracks: the four size measures answer one question — how big is a normal
pull request here — so the median is the row's large value, the p25–p75 band is the track's fill,
the median is a 2px tick, and p25/p75/p90/max stay as exact mono values beneath. The track is
`aria-hidden`; the visible numbers carry the values.

Why the tracks scale to p90: the captured sample's max is nearly three times its p90, so a 0–max
track compressed the middle half into a sliver. The right edge is p90 and the `max` value sits in
the scale line, so the tail is stated without flattening the body of the sample.

Why bands and types are bars: both are ranked shares, and a 0–100% track beside the count and
percentage makes the dominant row legible at a glance.

## State coverage

- **Loading (socket closed):** the last snapshot stays rendered.
- **Unpublished:** the empty panel names the PR Style agent, unchanged.
- **Read error:** the error message replaces the empty line, unchanged.
- **Degraded:** the warning names the forge failure and the page still renders the git-history
  facts, which the warning says are not a style reference.
- **Null measurement:** a distribution with no values renders an inert track and `n/a` in its
  median and scale.
- **No exemplars:** the exemplars panel states that no merged description was available to quote.
- **No scopes/prefixes/openers/headings:** each list keeps its heading and shows one muted empty
  line.
- **Long values:** repository and host chips wrap inside the 420px rail; an exemplar body wraps in
  its `pre`; a type chip ellipsizes inside its 136px label track.
- **Narrow workspace:** below 1240px the sheet becomes one column in DOM order (Sample, Branch,
  Size, Title, Description, Exemplars); no horizontal scroll.

## Responsive order

Desktop: rail and content side by side from 1240px; the sheet caps at 1440px and the rail track at
420px. Below 1240px the rail and column stack into the single sheet column with 16px between
cards. The page keeps its 56px bottom padding for the fixed notification region.

## Components

| Need | Decision | Component | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|
| Distribution track | Compose | `.discover-dist__track` with band and tick spans | 0–n, null p25/p50/p75/p90/max | Track `aria-hidden`; the numbers are text | `background`, `border-subtle`, `accent-surface`, `accent`, `foreground` |
| Ranked share bar | Compose | `.discover-band` grid with track and fill | 0–100%, long type names | Track `aria-hidden`; count and percentage are text | `background`, `border-subtle`, `accent` |
| Coverage meter | Reuse | `.discover-score` | 0 of n to n of n | Value is text; track `aria-hidden` | existing |
| Facts list | Reuse | `.discover-facts` | short and long values | `dl`/`dt`/`dd` | existing |
| Cards and headers | Reuse | `.panel`, `.panel__header`, `.panel__title`, `.panel__subtitle` | 0–n rows | `h2` per card, `h3` per subblock | existing |
| Exemplar quote | Reuse | `.discover-exemplar` with a mono number span | 1–3 bodies | `blockquote`; number is text | existing |
| Sheet | Reuse | `.discover-sheet`, `.discover-rail`, `.discover-col` | two columns, then one | DOM order is reading order | existing |

`design/tokens.json` is unchanged: the redesign adds no color, type, spacing, or radius value. It
reuses `accent` (bar and median track), `accent-surface` (interquartile band), `background` and
`border-subtle` (tracks), and the shipped fact, chip, panel, and score styles.
