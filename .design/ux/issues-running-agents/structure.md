# Issues overview — running agent panel structure

## Region

The panel stays the second panel of `.issues-overview__side`, below Automation and under the page
header. No region moves and no new container appears; the panel body stays flush so each strip
owns the full width.

```
panel (surface, 1px border, 30px header)
├─ panel header: "Running agents" + needs-answer badge only while an agent waits (C3)
└─ panel body (flush)
   └─ ol.issues-agent-summary
      └─ li.issues-agent-summary__item                     (one hairline rule between rows)
         └─ div.issues-agent-row     one strip, full width (C1/C2/C4/C5/C12/C13)
            ├─ a|span.issues-agent-row__issue   44px mono muted tracker link  (C1)
            ├─ button.issues-agent-row__open    flex 1, title + meta          (C2/C4/C5/C13)
            │  ├─ span.issues-agent-row__title   one line ellipsis, no placeholder
            │  └─ span.issues-agent-row__meta    trailing, gap 6px
            │     ├─ needs answer badge (only with a question)                (C3)
            │     ├─ span.issues-version mono    worker version               (C13)
            │     ├─ span.issues-agent-row__sep  `·` (aria-hidden)
            │     └─ span.issues-agent-row__elapsed mono-small tabular        (C4)
            └─ button.issues-agent-row__close   quiet destructive word        (C12)
```

## Order and hierarchy

- Identity left, content middle, changing facts right, destructive word last.
- The row carries three controls, in this DOM order: the issue-number anchor opens the tracker,
  the select button fills the middle of the strip and marks the agent, and the `Close` command on
  the trailing edge closes the issue as not planned and stops that agent. The anchor stays
  because the Focus page renders no issue link, so it is the only route from a running agent to
  its tracker issue (C8).
- Hover and selection paint the whole strip, including `Close`; the selected strip takes the 2px
  accent left edge and an accent issue number.
- Tab order per row: tracker anchor, select control, `Close`. The empty state adds no focus stop.
- Rows sort by issue number through the existing store; the list never re-sorts and never
  animates.
- Row height stays 28px: 2px 10px padding around the strip's 24px close control, with a
  `border-subtle` rule between rows. The panel header sits directly above the first row.
- The version and elapsed value render as one joined mono fact (`1.69.1 · 38m`) so the trailing
  edge has one reading line instead of three competing labels.
- A titleless row renders no title span: the number carries identity and the select control's
  accessible name states the issue. The meta group keeps its trailing position.

## States

| State | Rendering |
|---|---|
| Default row | Issue number, title, worker version `·` elapsed, and the `Close` word |
| Long title | One line, ellipsis, full text in the row tooltip; no column resize, no wrap |
| Titleless | Number, version `·` elapsed, `Close`; no `Issue <n>` duplicate |
| Question waiting | Adds a `needs answer` warning badge at the head of the meta group |
| Hover | Whole strip takes `row-hover`; `Close` lifts to `foreground` |
| Selected | Whole strip takes `accent-surface`, 2px `accent` left edge, accent issue number |
| Close hover | The word takes `error-surface`, `error` text, and an `error` outline |
| Keyboard focus | The shared 2px `ring` outline with 1px offset on each of the three controls |
| Empty | Centered stack: 20px `Bot` mark (`aria-hidden`), `No agents running`, one muted line |
| Malformed `startedAt` | The raw value renders in the elapsed slot |
| Many agents | The side column scrolls; rows keep their height and the header stays above the list |

## Responsive priority

- ≥1100px: two overview columns; the panel is the left side column and keeps the flexible title.
- <1100px: single column; the panel moves below Automation at full width. The fixed 44px number
  column keeps titles aligned at both widths.
- The supported floor is 1024×720. The title absorbs every width change; the number, meta, and
  close controls never shrink and the strip never scrolls horizontally.

## Accessibility

- Three focusable controls per row in Tab order: the tracker anchor, the select control, and the
  close command. Each keeps visible text; the select control's accessible name names the issue
  because a titleless row cannot rely on visible title text.
- The badge is a word, not a colour-only mark; elapsed uses tabular figures in mono-small.
- The full title is available through the row's tooltip and the output pane heading.
- The empty state is a plain list item, not an interactive target; its icon is decorative.

## Out of scope

Panel header copy, the Automation panel, the Agents card grid, and the Runs page list keep their
current structure. No token, OpenUI entry, or Storybook story changes.
