# Flow commit changes — component requirements

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Commit metadata | Compose | — (`.panel`, `.kv-grid`, `.badge`) | Existing panel specimens | sha, subject, time, forge link, purpose copy; long subject and missing link | Native `h2`; link text names the target; sha is selectable text | Existing `surface`, `border`, `muted-foreground`, `mono` |
| Stacked file diffs | Reuse | — (`FlowDiff`, extracted page component) | — (page component, not a design-system component) | `FlowFile[]`; zero, one, many; omitted body; both layouts; code and prose paths | File headers are text, not controls; toggle has an accessible name and `aria-pressed`; diffs expose line numbers as text | Existing diff palette, `success-surface`, `error-surface`, `accent-surface` |
| Changes panel | Compose | — (`.panel`, `.panel__header`, `.badge`) | Existing panel specimens | count = file list length; empty state; long path wraps | `h2` heading; count is plain text | Existing spacing and panel tokens |
| Layout toggle | Reuse | `Button` outline, size `sm` | Existing design-system button stories | shown once above a multi-file stack; once inside a single file header; `aria-pressed` follows split | Visible label `Side by side` / `Unified`; native button | Existing button tokens |
| Verification panel | Reuse | — (existing Flow commit detail markup) | — | existing status, command, output, CI link states | Existing markup and labels | Existing status and panel tokens |

## Component details

### FlowDiff (extracted from `FlowMode.svelte`)
- Decision: extract the snippet into `.devboard/client/lib/components/FlowDiff.svelte` and use it
  from the commit page, the file tab, and the decision detail.
- Why: three surfaces already render the same diff body; duplicating the renderer, theme wiring,
  and layout state would create a second implementation.
- Real API: `files: FlowFile[]`; owns unified/split state; renders one header per file with path,
  status badge, and `+insertions/-deletions`; renders the first hunk header; renders `DiffView`
  with the dashboard theme and highlighting; renders the existing omitted message.
- States: empty (no files), one file, many files, omitted body, unified, split.
- Edge cases: a path longer than the viewport wraps in the header; a binary or oversized file
  renders its message and no body; layout persists while the tab stays open.
- Accessibility: the toggle is a native button with `aria-pressed`; file paths and counts are
  text; diff gutters are not interactive.
- Storybook/OpenUI: unchanged; it is a Flow page component, not a catalogued design-system piece.

### FlowCommitDetail changes panel
- Decision: compose the existing panel and `FlowDiff`; no new design-system component.
- Why: the commit page already owns panels and the diff renderer is shared.
- Real API: `.devboard/client/lib/components/FlowCommitDetail.svelte` gains one panel between the
  Commit and Verification panels, with `data-testid="flow-commit-changes"`.
- Data: `checkpoint.files` is the commit's own `FlowFile[]`.
- States: empty, one file, many files.
- Accessibility: `h2` heading, count as plain text, diffs read in document order.
- Tokens: existing panel and diff tokens only.

## Design-system impact
- No `DESIGN.md`, DTCG token, OpenUI catalog, or Storybook change is required: the page composes
  shipped primitives and keeps the existing diff palette.
- A designmd research receipt is therefore not required; no design-system artifact is mutated.
