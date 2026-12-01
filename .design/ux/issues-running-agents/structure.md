# Issues overview — running agent list structure

## Region

The list stays the second panel of `.issues-overview__body`, beside Automation and under the page
header. No region moves and no new container appears; the panel body becomes flush so the list
rows own their full width, matching the queue and runs lists.

```
panel (surface, 1px border, 30px header)
├─ panel header: "Running agents" + needs-answer badge only while an agent waits (C5)
└─ panel body (flush, scrolls)
   └─ ol.issues-agent-summary
      └─ li.issues-agent-summary__item                    (flex row, gap 8px)
         ├─ div.issues-agent-row   44px / minmax(0,1fr) / auto   (C1/C2/C4/C5)
         │  ├─ a.issues-agent-row__issue  44px mono, muted        (C1, C8)
         │  └─ button.issues-agent-row__open  grid columns 2–3    (C2/C4/C5)
         │     ├─ span.issues-agent-row__title   one line ellipsis  (C2, P0)
         │     └─ span.issues-agent-row__meta    auto, gap 6px      (C4/C5, P1/P0)
         │        ├─ needs answer badge (only with a question)      (C5)
         │        ├─ worker version mono, muted                     (C13)
         │        └─ elapsed mono-small, tabular, muted             (C4)
         └─ button.issues-agent-row__close    per-row close command (C12)
```

## Order and hierarchy

- Identity left, content middle, changing facts right. The eye lands on `#number`, then reads the
  operator-authored title, then checks the right edge for a block or a long run.
- The row carries three controls, in this DOM order: the issue-number anchor opens the tracker,
  the select button fills the rest of the strip and marks the agent, and the `Close` command sits
  after the strip and closes the issue as not planned and stops that agent. The anchor stays
  because the Focus page renders no issue link, so it is the only route from a running agent to
  its tracker issue (C8).
  Tab order follows issue order, so each row contributes its own stops rather than one.
- Rows sort by issue number through the existing store; the list never re-sorts and never
  animates.
- Row height is 28–30px with 6px 10px padding and a `border-subtle` rule between rows. The
  header sits directly above the first row, and a `secondary` fill marks hover.

## States

| State | Rendering |
|---|---|
| Default row | Issue number, title, worker version, elapsed, and the `Close` command |
| Long title | One line, ellipsis, full text in the `title` tooltip; no column resize, no wrap |
| Question waiting | Adds a `needs answer` warning badge before the version and elapsed values |
| Hover | `secondary` fill from the row's left to right edge; `Close` strengthens its border and text |
| Keyboard focus | The global 2px `ring` outline with 1px offset on each of the three controls; the anchor also turns accent and underlines, `Close` also takes the error surface |
| Empty | One muted line `No agents running.` with row padding; not focusable |
| Malformed `startedAt` | The raw value renders in the elapsed slot |
| Many agents | The panel body scrolls; rows keep their height and the header stays fixed |

## Responsive priority

- ≥1100px: two overview columns; the list is the right column and keeps the flexible title.
- <1100px: single column; the list moves below Automation at full width. The fixed 44px number
  column keeps titles aligned at both widths.
- The supported floor is 1024×720. The title absorbs every width change; the number and meta
  columns never shrink and the row never scrolls horizontally.

## Accessibility

- Three focusable controls per row in Tab order: `a.issues-agent-row__issue` (open the tracker),
  `button.issues-agent-row__open` (select the agent), `button.issues-agent-row__close` (close the
  issue). Tab order follows issue order, so a five-agent list is fifteen stops; Enter on the anchor
  leaves the dashboard for the tracker, Enter or Space on the two buttons runs that command.
- Visible text supplies each accessible name (`#225`, title, `needs answer`, `5m`); the anchor's
  `aria-label` names the issue number and title, the `Close` button's names the issue number. The
  badge is a word, not a colour-only mark; elapsed uses tabular figures but keeps mono-small type.
- The full title is available through the row's tooltip and the focus page heading.
- The empty state is a plain list item, not an interactive target.

## Out of scope

Panel header copy, the `Open Agents` button, the Automation panel, the Agents card grid, and the
Runs page list keep their current structure. No token, OpenUI entry, or Storybook story changes.
