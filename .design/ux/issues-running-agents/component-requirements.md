# Issues overview — running agent panel component requirements

Catalog read: `openui.json` (Button, IconButton, Input, PageHeader, StageTrack) and `stories/`
(design-system overview, PageHeader, StageTrack). The panel is a page-level list, like the queue
and runs lists, so it composes the shipped `Button` primitive in its `bare` form over native
elements. The `Button` primitive's variant geometry does not fit a full-width strip, so the row,
its select control, its tracker anchor, and its close word are page-level list styles that read
the same tokens.

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Running-agent strip: number, title, version, elapsed, question badge, close word | **Modify** the page-level list row style (`.issues-agent-row`) | None (list row, not a catalog primitive) | — (page-level; the badge and the ticking elapsed cell are covered by `client/lib/components/IssuesWorkspaceAgentRow.test.ts`) | 0 agents; 1 agent; 5+; long titles; titleless issue; malformed `startedAt`; question 0/1; narrow and wide panel | Tracker anchor, select control, and close command in that DOM order; select control names the issue even without a title; the 2px ring on each control; badge text states the meaning | `foreground`, `muted-foreground`, `border-subtle`, `row-hover`, `accent-surface`, `accent`, `error-surface`, `error`, `mono-small` |
| Panel body | **Reuse** `.panel__body--flush` and `.panel` | Panel (existing) | — | Empty list, many rows, scroll | Scrolling stays inside the panel | none |
| Empty state | **Compose** the shared centered empty pattern from the Discover placeholder and the agent empty states | None (page-level state) | — | Zero agents | Decorative 20px `Bot` icon is `aria-hidden`; the title states the absence | `muted-foreground`, `foreground` |
| Count | **Reuse** the Automation facts line `Agents · N running` | Existing | — | 0/1/many | Text, no colour-only meaning | `muted-foreground` |

## Data variety

- Rows: zero (centered empty state), one, and the live six-agent overview; the worker supports
  more and the side column scrolls.
- Titles: short fixture titles, 120-character operator sentences, and a titleless queue read;
  tooltip always available when a title exists.
- Time: 0s, minutes, hours; a non-ISO `startedAt` renders verbatim.
- Question: absent on most rows, present on at least one; the badge appears and disappears with
  the state push while the elapsed value stays.
- Version: one value repeated across the fleet and a mixed fleet during a worker migration.
- Width: 1440×900 two columns and 1024×720 single column; the fixed columns never shrink.

## Catalog additions

None. No token changes: every value maps to an existing custom property and the approved 2px
spacing scale (4px, 6px, 8px, 10px, 16px, 24px) plus the documented 44px identifier column and
24px close control. `DESIGN.md` updates the existing running-agent row and close entries and adds
the empty state; `design/tokens.json` is untouched and its projection remains current. The
`designmd` MCP server is not mounted in this session, so no design-kit research was recorded;
no new color, type, or shape vocabulary enters the design system.
