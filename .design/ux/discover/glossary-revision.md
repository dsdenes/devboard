# Discover Glossary — redesign revision (issue #2217)

This revision covers one element: `#workspace-discover > div.mode-body.discover-body` on the
Glossary page. The mode's page inventory, journeys, and shell decisions stay as
`brief.md`, `content-inventory.md`, `significance.md`, and `structure.md` record them; this file
records the glossary page's own evidence, information decisions, and structure after the redesign.

## Page identity

- Route: `/` → Discover mode → Glossary (`data-testid="discover-panel"`, `data-tab="glossary"`).
- Title: Glossary. Subtitle: the visible term count, the active significance filter, and the
  bounded-context count.
- Entry points: the sidebar's Glossary entry (with its term count), the command palette's glossary
  focus, and the Glossary Agent's own page.
- Roles/auth: none. The dashboard has no accounts; the page is read-only.

## Primary goal

Understand what a bounded context's terms mean and which of them matter, so the operator can judge
whether the published artifact is worth trusting and what the next crawl should target. Success
signal: the operator locates a term, reads its meaning, and ranks it against its siblings without
horizontal scrolling or losing the term's identity.

## Arrival context

The operator arrives after a crawl published (or after opening Discover to review a previous
publication). They know the project; they do not know the crawl's vocabulary. The page is scanned,
not read: 6 bounded contexts and 54 terms at the captured state, and the glossary is the only place
those terms exist.

## Journeys

1. **Review a context's vocabulary.** Trigger: published artifacts. Steps: pick the context card,
   scan its rows top-down (already ranked by significance), read a definition, note the code the
   term names. Success: the operator can state which terms matter. Failure: nothing published —
   the empty panel names the Glossary Agent start. Exit: sidebar or another context.
2. **Find a known term.** Trigger: the operator has a term in mind. Steps: search, read the single
   matching row. Failure: no match — the filtered-empty panel names the filter and offers
   `Clear filters`. Recovery: clear or broaden the search.
3. **Raise or lower the significance floor.** Trigger: the list is dominated by low-scoring terms.
   Steps: move the floor slider; the subtitle and card counts restate what is shown. Failure: no
   scores published — the switch and slider are disabled, and the subtitle says so.
4. **Decide whether a context is worth opening.** Trigger: six cards, only some relevant. Steps:
   read each card's count and score band. Success: skip without reading rows.

## Non-goals

The page does not edit terms, trigger one context's crawl, or navigate into a separate term page
(the shipped page keeps terms inline).

## Content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| G1 | Bounded-context name | `glossaries[].titles` | 1, 4 | choose a card | Keep | The grouping dimension |
| G2 | Term count per context | `concepts.length` | 1, 4 | skip a thin context | Keep | One number, card header |
| G3 | Significance band per context | `glossarySignificance` | 4 | skip a low-value context | Keep (new) | Derived, two numbers, card header |
| G4 | Term name | `prefLabels` | 1, 2 | identify the term | Keep | P0 |
| G5 | Significance score | `glossarySignificance[].score` | 1, 3 | rank terms | Keep, with a meter | The list's sort key |
| G6 | Significance reason | `glossarySignificance[].reason` | 1 | trust the score | Keep as tooltip | Long prose, on demand only |
| G7 | Definition | `definitions` | 1, 2 | understand the term | Keep | P0, reading measure |
| G8 | Usage identifiers (up to 8) | `glossaryUsage[].examples` | 1 | connect the term to code | Keep, first 3 + count | Connects vocabulary to the repository |
| G9 | Usage count and file count | `glossaryUsage[].count/files` | — | — | Drop | No journey reads a raw match count |
| G10 | Concept kind, origin, status | `concepts[]` | — | — | Drop as a column | Row attributes keep them for tooling |
| G11 | Invalidated-term count | derived | 1 | explain an empty context | Keep when non-zero | Only in the empty state |
| G12 | Search field | client state | 2 | narrow the list | Keep | P0 filter |
| G13 | Significant-only switch | client state | 3 | hide low scores | Keep | P0 filter |
| G14 | Floor slider and value | client state | 3 | set the floor | Keep | P0 filter |

## Significance inventory

`score = 20 × (0.35·goal + 0.25·action + 0.15·frequency + 0.15·unique + 0.10·risk)`

| ID | Information | Goal | Action | Frequency | Unique | Risk | Score | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---:|---|---|
| G7 | Definition | 5 | 4 | 5 | 5 | 2 | 91 | P0 | In the row's main cell |
| G4 | Term name | 5 | 4 | 5 | 5 | 2 | 91 | P0 | First cell |
| G5 | Significance score | 5 | 4 | 4 | 5 | 2 | 87 | P0 | Second cell, number plus meter |
| G1 | Context name | 5 | 3 | 4 | 5 | 2 | 82 | P0 | Card header |
| G8 | Usage identifiers | 3 | 3 | 4 | 4 | 1 | 70 | P1 | Under the definition, three chips |
| G12 | Search | 4 | 3 | 4 | 3 | 1 | 66 | P1 | Toolbar, first control |
| G13 | Significant-only switch | 3 | 4 | 3 | 3 | 1 | 65 | P1 | Toolbar, trailing cluster |
| G14 | Floor slider | 3 | 3 | 2 | 3 | 1 | 52 | P2 | Toolbar, trailing cluster |
| G2 | Term count per context | 3 | 2 | 4 | 3 | 2 | 57 | P2 | Card header |
| G3 | Significance band | 3 | 3 | 2 | 4 | 1 | 55 | P2 | Card header, beside the count |
| G6 | Significance reason | 2 | 1 | 3 | 5 | 1 | 48 | P2 | Tooltip on the score |
| G11 | Invalidated count | 2 | 2 | 1 | 5 | 2 | 40 | P2 | Empty state only |
| G9 | Usage counts | 1 | 1 | 2 | 2 | 1 | 25 | P3 | Dropped |
| G10 | Kind/origin/status | 1 | 1 | 2 | 2 | 2 | 28 | P3 | Row attributes only |

## Measured defect of the shipped page

Live dashboard, 2101×1017 viewport, 1.25 device scale, 1702px-wide table:

| Symptom | Measurement |
|---|---|
| Definition line runs unreadably long | definition column 1148px, about 190 characters per line |
| Usage rests far from its term | usage column a fixed 240px at the table's right edge, separated by the definition |
| Filter toolbar is mostly empty | a `surface-raised` box 1704px wide whose search field was capped at 240px |
| Significance has no scale | a 104px column holding a bare number, though it is the list's sort key |
| Six cards repeat the same table head | six stacked full-width panels, 2731px of scroll at 8px apart |

## Structure

Regions, in order:

1. **Activity bar** — unchanged, shared with every agent page.
2. **Notice stack** — error and interrupted notices, unchanged.
3. **Page header** — `Glossary` title, identity line, and one action row holding the filter
   toolbar.
4. **Filter toolbar** — one row on the raised surface: the search field takes the room it needs,
   then the significant-only switch, a hairline divider, and the floor slider with its value.
5. **Context cards** — one card per bounded context, tiled by a grid that holds two cards from
   about 1400px of workspace and one card below that. The header names the context, its term
   count, and its score band. Each row is one term: name, score, then the definition with its
   usage identifiers beneath.
6. **Empty states** — unpublished, termless, all-invalidated, and filtered-empty panels,
   unchanged in copy and control.

Why a card grid rather than one full-width table: a definition is prose, so its column has a
reading measure. A 1700px table forces either a 1000px definition or a dead right-hand column. Two
cards per row put that measure into a bounded column and use the width for a second context.

Why the usage sits under its definition: the definition and the identifiers answer one question —
what does this term mean here — and a separate trailing column separated them by the width of the
definition.

Why the score became a number plus a meter: the list is sorted by score, so the score is the row's
ranking. The meter states the rank without reading six rows, and the number keeps the exact value.

## State coverage

- **Loading (socket closed):** the last snapshot stays rendered; the toolbar is inert as shipped.
- **Empty (no glossary):** the unpublished panel with the agent start instruction.
- **All terms invalidated:** the invalidated panel, no filters can restore a term.
- **Termless context:** the termless panel.
- **Filtered empty:** the filtered-empty panel with `Clear filters`.
- **Unscored glossary:** the switch and slider are disabled; the score cell reads `—`; card
  headers carry the count alone; the subtitle says no significance scores were published.
- **Long values:** a long definition wraps inside the reading measure; a long identifier wraps
  inside its chip; the fourth identifier and beyond collapse into `+N` with the full list as its
  title.
- **Narrow workspace:** one card per row below the grid's minimum; no horizontal scrolling.

## Responsive order

Desktop: two cards per row from about 1400px of workspace, one card below. The page caps its
content at 1560px so a single card never grows a 1000px definition. The toolbar wraps its filter
cluster under the search field when the workspace is too narrow for one row.

## Components

| Need | Decision | Component | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|
| Score with rank | Compose | `span.discover-score` + track + fill | 0–100, missing | The number is the visible value; the track is `aria-hidden` | `accent`, `border-subtle`, `background` |
| Definition with usage | Compose | `span.discover-term__body` | prose, 0–8 identifiers, long names | Chips are `code`; `+N` names the rest in `title` | `code-chip` as shipped |
| Context card header | Reuse | `panel__header`, `panel__title`, `panel__subtitle` | name, count, optional band | `h2` per card | none |
| Filter toolbar | Modify | `.discover-glossary-controls` | search, switch, slider | Existing labels and test ids kept | `surface-raised`, `border` |
| Card grid | New layout rule | `.discover-glossary__list` | 0–n contexts | Reading order = DOM order | `base`/`loose` steps |

`design/tokens.json` is unchanged: the redesign adds no color, type, spacing, or radius value, and
reuses `accent` (active indicator), `border-subtle`, `background`, and the shipped chip style.
