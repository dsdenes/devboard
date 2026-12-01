# Issues overview page identity — redesign (#2236)

One operator report against the Issues overview. The selected element is the page identity's `h1`,
`#workspace-issues > section.issues-overview > header.page-header > div.page-header__row >
div.page-header__identity > div.page-header__headline > h1.page-header__title`, which read
`Issue automation` over the repository subtitle. The element lives on the Overview page of the
Issues mode (`/`, `#workspace-issues`), the page the mode rail and the sidebar open first.

Skill mapping: this repository records small operator-report batches as one consolidated file per
surface, following `.design/ux/operator-ui-tweaks/validation.md` and
`.design/ux/issues-poll-status/validation.md`. Brief, information inventory, significance,
structure, component decision, and validation are the sections below. No separate A2UI wireframe
was produced: the change is one page-identity line inside the existing shared `PageHeader`, so a
structural wireframe would restate the specification instead of deciding anything.

## Brief

- **Page identity.** Issues mode → Overview (`/`, `#workspace-issues`), no auth or role. Entry
  points: the Issues rail tab (Alt+2), the sidebar's `Overview` row, the status-bar issues
  indicator, the command palette, and a restored layout. The workspace tab that opens is titled
  `Overview`, and the sidebar row that opens it is labelled `Overview`.
- **Primary goal.** Read the state of the repository's issue automation — whether the worker runs,
  what it is running, and what it has queued — before opening one agent or changing the lifecycle.
- **Secondary goals.** Open a running agent's output; compare the queue and the cooldowns.
- **Arrival context.** The operator arrives from the mode rail or the status-bar indicator, knows
  the repository, and wants the page to say where they are before it says what it holds.
- **Relationship to other pages.** The sidebar's other Issues rows (`Agents`, `Issues`, `Runs`,
  `Draft goals`) are sibling pages of the same workspace; each names itself in the same shared
  page identity. The agent focus page is downstream of a running-agent row.
- **Journeys.** *Orient.* Open Issues → read the page identity → read the Automation panel's
  poll line and facts. Success: the header names the mode, the page, and the repository without
  repeating the panel below it. Failure: no state has arrived yet → the panels say so, the identity
  stays. *Open an agent.* From the identity, scan Running agents and open one row.
- **Non-goals.** Changing the lifecycle controls, the poll line, the running-agent rows, the
  agent-output panel, or any other Issues page's identity.
- **Assumptions.** The page name is the one the sidebar and the workspace tab already use; the
  mode name is already in the rail, so an eyebrow is a breadcrumb, not a new claim.

## Information inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| I1 | Page name (`Overview`) | workspace tab, sidebar row | orient | yes | yes | The page must name the thing the operator clicked. |
| I2 | Mode breadcrumb (`Issues`) | mode rail | orient | yes | yes | Distinguishes this Overview from Flow's and Discover's. |
| I3 | Repository (`owner/repo`) | `issues.repoLabel` | orient | yes | yes | The page automates one repository; the shared shell names none. |
| I4 | Feature phrase (`Issue automation`) | none but the panel title | — | no | removed | Duplicated the `Automation` panel title 12px below it, under a page the sidebar calls `Overview`. |
| I5 | Lifecycle badge | snapshot `lifecycle` | — | no | not added | The sidebar row and the Automation panel already state it; a third copy would not be a new fact. |

## Significance

`score = 20 × (0.35·goal + 0.25·action + 0.15·frequency + 0.15·unique + 0.10·risk)`

| ID | Goal | Action | Frequency | Unique | Risk | Score | Priority |
|---|---:|---:|---:|---:|---:|---:|---|
| I1 | 4 | 3 | 5 | 4 | 2 | 75 | P1 |
| I2 | 3 | 2 | 5 | 3 | 1 | 60 | P1 |
| I3 | 3 | 2 | 3 | 4 | 1 | 55 | P2 |

The identity is not an action surface; it earns its place by orienting, so it stays one compact
block above the panels and carries no control of its own.

## Structure

One `PageHeader` (`flat`, stacked) in the order the shared component already defines: `overline`
eyebrow `Issues`, `page-title` `Overview`, `body-small` subtitle `owner/repo`, nothing to the right.
The stacked layout is unchanged from the other Issues pages (`Open issues`, `Runs`, `Draft goals`)
and from the sibling `Agents` page, so no new region, control, or spacing step appears. The
identity block is 57px tall in every theme and every supported width, and the 12px page gap above
the panel grid is the existing Issues page gap.

Responsive: the supported viewport is at least 1024×720 and the shell guards everything below it,
so no mobile order exists. The title names a fixed page label, so it never ellipsizes; the
subtitle wraps as it already did.

States: the identity is static. It does not change with loading, empty, error, or permission
states — those belong to the panels below it, which keep their own lines.

## Component decision

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Page identity with mode breadcrumb | Reuse | `PageHeader` (`page-header.svelte`) | `Design System/PageHeader` | static: eyebrow, title, subtitle | `<header>` with one `h1`; eyebrow is a `p` | `page-title`, `overline`, `body-small`, `muted-foreground` |

No component, prop, token, OpenUI entry, Storybook story, or `DESIGN.md` sentence changed. This is a
consumer passing the props the shared component already owns, so no `designmd` mutation or
design-system synchronization was required. `eyebrow` is not a new variant: the `Agents` page and
the agent focus page already pass it.

## Validation

Commands, run from `.devboard` in the worktree (`.worktree/issue-2236`):

```bash
bun install --frozen-lockfile
bun run build            # Vite build plus the embedded-asset copy
bun run check            # svelte-check --tsconfig ./tsconfig.json
bun test client/lib/page-identity.test.ts
```

`bun run check` reports 0 errors, 0 warnings across 1840 files, and the identity test passes its
four cases, including the Overview title. `verification_run` with `{"check":"typecheck"}` still
reports the same four `TS7006` errors in `client/lib/components/Sidebar.test.ts` on this worktree
and on the untouched integration checkout; that test file is not part of this change and the
project's own type gate (`bun run check`) is green.

Browser evidence: Vite dev (`bunx vite --port 5199`) serving the worktree client with its REST and
WebSocket proxy pointed at the running dashboard, so the page rendered live Issues state. Tabs:
OMP managed WebKit, device scale factor 1.25, themes toggled through the activity bar's theme
control.

| Viewport / theme | Evidence | Measurements | Result |
|---|---|---|---|
| 2101×1017 dark | `overview-2101-dark.png` | header 1692×57, eyebrow 12px, title 24px, `scrollWidth === 2101` | eyebrow, title, and repository whole; no horizontal overflow |
| 1440×900 dark | `overview-1440-dark.png` | header 1031×57, `scrollWidth === 1440` | same identity; no clipping |
| 1024×720 dark | `overview-1024-dark.png` | header 615×57, `scrollWidth === 1024` | same identity at the supported minimum |
| 1440×900 light | `overview-1440-light.png` | title `#1f2328`, eyebrow `#57606a` | light tokens resolve; no clipping |
| 1024×720 light | `overview-1024-light.png` | `scrollWidth === 1024` | same identity; no horizontal overflow |

The title's `clientWidth` and `scrollWidth` agree at every captured width, so the shared
single-line rule never engages. Eyebrow tracking is the `overline` 0.08em the token declares, and
the browser reported no console entries during the captures.

Dependent pages: `page-header.svelte` is untouched, so every other consumer renders byte-identical
markup. The sibling `Agents` page already shows the same eyebrow-over-title grammar.

## Not run

- `designmd` MCP research: no design-system artifact is mutated (existing props only).
- The Playwright operator suite under `.devboard/e2e/`: it starts a fixture dashboard and warms
  every background family against the live forge, which this one-page identity change does not
  need; the header was checked in the real client against live state instead.
- Mobile layout: the shell declares 1024×720 its minimum supported viewport and shows the
  unsupported-viewport notice below it.
- A contrast measurement: the identity reuses the existing `foreground` and `muted-foreground`
  pairs the page header already ships in both themes, and no color value changed.
