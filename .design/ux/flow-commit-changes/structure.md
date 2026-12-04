# Flow commit changes — structure

## Regions
| Order | A2UI ID | Region | Journey | Items | Priority |
|---|---|---|---|---|---|
| 1 | region_commit | Commit panel: header and metadata | 1, 2, 3 | C1, C2, C3, C6, C8 | P0 |
| 2 | region_changes | Changes panel: file count and stacked diffs | 1, 2 | C4, C5, C9 | P0 |
| 3 | region_verification | Verification panel | 3 | C7 | P0 |

## Primary action
- Action: none beyond reading. The commit page is read-only; the diff layout toggle is the only
  control, and it changes presentation, not data.
- Why: accepting, refusing, and discussing stay on the decision surfaces that own them; a commit
  is evidence, not an approval target.
- Where it lives: the diff layout control sits above a multi-file stack (or in the single file's
  header) and never inside the commit metadata.

## State coverage
- Empty file set: the Changes panel states `No changed files were recorded for this commit.` and
  renders no diff body.
- One file: one file header with path, status, and counts, the layout control in that header.
- Many files: one layout control for the stack, then each file header and diff in path order.
- Omitted file: the existing `binary`, `large`, or `unreadable` message replaces only that file's
  diff body.
- Restoring or stale: the existing Flow error/notice regions own connection and restore messages;
  the commit panel shows the last snapshot it received.
- Missing commit: the Flow tab keeps the existing `This commit is no longer listed.` state.
- Loading: the commit opens from the mounted Flow snapshot; no skeleton is needed.
- Error: a failed read keeps the Flow notice region and the last known commit content.

## Responsive order
- Desktop: one scrolling column, Commit → Changes → Verification, full width.
- Narrow (1024px): the same order. The diff scrolls horizontally inside its own body; metadata
  wraps at its value, never clipping the sha or message.
- Collapsed/moved/hidden: nothing collapses. A long stack scrolls with the column instead of
  nesting a second vertical scroller.

## Rationale
- Changes sit directly under the commit identity and before verification: the code is the review
  target, verification is the trust signal that follows it.
- Every file is shown, because the user chose a GitHub-style commit page; no file picker or
  selected-file state is introduced.
- One stack-level layout control replaces one control per file header only when more than one file
  is shown, so one commit cannot offer twenty controls that all toggle the same state.
- The panel reuses the shipped diff renderer and its theme tokens; no second renderer or new
  color is introduced.
- Alternatives rejected: a file list plus selected diff (not what was asked), a link to the
  session-wide file tab (shows the wrong scope), and per-file layout memory (would need new
  persistence with no review benefit).
