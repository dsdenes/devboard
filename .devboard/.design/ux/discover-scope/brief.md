# Discover scope strip — brief

Slug: `discover-scope`. Scope: `section.panel.discover-scope` — the strip `DiscoverWorkspace`
renders above every Discover page. Supersedes the layout recorded under
`.devboard/.design/ux/discover-remote-target/` (issue #775). Design artifacts live under
`.devboard/.design/` per the harness convention; the interface is the harness's own UI.

## Page identity

- Route: Discover mode (the mode rail's Discover tab), every page; the strip is the first region
  of `#workspace-discover`, above the page header.
- Editable only on the Overview page and only while `discover.remoteAvailable` is true (the
  harness source checkout). Every other page reads the scope.
- Entry points: the Discover rail tab, the sidebar's Discover pages, and the command palette.

## Primary goal

Answer one question before any Discover content: which repository will these actions read and
write? The observable success signal is that every control on the page acts on the scope the
strip names, without the operator inferring it from a second control.

## Secondary goals

- Switch to a saved target without leaving the page.
- Save a GitHub repository URL as a new target; the save clones it once and starts no discovery.
- Remove one saved target.
- Return to the served checkout while keeping every saved target.

## Arrival context

The operator is running the harness source checkout, has discovered at least one remote project,
and arrives on Overview or a read-only page carrying the repository identity in the page header.
The strip is the first region, so it is read before the sheet, the glossary, or a skill page.
Desktop viewport, local network.

## Relationship to other regions

- Upstream: the rail, the sidebar, and the page header's start control.
- Downstream: every Discover page renders the bytes of the scope the strip names.
- Loops: saving, switching, removing, and returning redraw the strip and the page in place; the
  strip never navigates.

## User journeys

J1 — Confirm and switch the target.

- Trigger: the operator wants the artifacts of a repository discovered earlier.
- Steps: read the strip's active row; press another saved row.
- Success: one `switchDiscoverRemote` frame, the pressed row becomes the only accent row, and no
  clone or crawl starts.
- Failure: the active scope is stated more than once, so the operator cannot tell which statement
  the page follows; or a row gives no sign that it is actionable.

J2 — Save a new target.

- Trigger: the operator needs a repository that was never saved.
- Steps: read the field label, type the URL, press `Save URL`.
- Success: one `saveDiscoverRemote` frame with the trimmed URL; the strip names the clone while it
  runs, then the new row is active.
- Failure: the field has no visible name, or the submit sits inside the row list and reads as a
  row action.

J3 — Remove one saved target.

- Trigger: a saved target is stale.
- Steps: scan the rows, press that row's `Remove`.
- Success: one `removeDiscoverRemote`; only that row disappears; when it was active the served
  checkout becomes the scope.
- Failure: the remove word is styled as a second submit, or it looks like it removes the scope.

J4 — Return to the served checkout.

- Trigger: the operator continues with this checkout's artifacts.
- Steps: press the `Served checkout` row.
- Success: one `clearDiscoverRemote`; every saved target stays; the served row takes the accent
  treatment.
- Failure: the return reads as deleting the saved targets, or as a footer action unrelated to the
  scope.

## Failure routes

- Refused save (malformed URL, active run, clone in flight): the concrete cause renders beside the
  form; the typed URL stays.
- Refused switch, remove, or return: every scope control is disabled with the reason in its
  `title`, and the strip raises the server's message.
- Failed clone: the previous scope stays active and the saved rows are unchanged.
- Disconnected socket: the form and every scope row are disabled with `Not connected`.
- A remote target that is not in the retained list: the strip names it in the scope line and offers
  the served row, so the scope is never unnamed.

## Non-goals

- The wire contract, retention, and clone pipeline.
- A filled primary action; the page header keeps it.
- Sorting, filtering, renaming, or reordering saved targets.
- Any second presentation of the saved targets.

## Assumptions

- Saved targets arrive newest first; the row order follows the replay.
- The active target is either one saved URL or the served checkout.
- The supported viewport is at least 1024×720; the workspace is replaced below it.
