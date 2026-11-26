# Discover scope strip — structure

## Observed defect

The captured element (`section.panel.discover-scope` body, 2026-11-26) stated the same URL three
times: a mono scope line, a one-option `Saved target` dropdown, and the active row of a bordered
list. The header stated the kind twice (`Saved target` badge plus the dropdown label) and carried a
`1 saved` count for a one-row list that was already visible. The save form nested a
`surface-raised` band inside the panel for a single field, so the eye crossed two frames to reach
one input. `Clear` sat on its own right-aligned footer row, detached from the scope it changed.
The dropdown and the list were two controls for one decision.

## Regions and order

Top to bottom inside `section.panel.discover-scope`:

1. `region_header` — the 30px `panel__header`: `Discover scope` in `panel-title`, the source-only
   `devboard` marker after it. No kind badge, no count. P2 chrome.
2. `region_scopes` — one bordered list (`border-subtle`, 4px radius), the only statement of the
   scope:
   - `row_served` — the served checkout: the 11px/600 `Served checkout` word and the served
     project in mono; the full-row button returns to it (`clearDiscoverRemote`). An `Active`
     badge on this row while the checkout is the scope. P1, first row so the base scope is always
     named and always one press away.
   - `row_saved` — one row per saved target, newest first: the mono URL (ellipsized, full value in
     its tooltip) in a full-row button that switches to it (`switchDiscoverRemote`), an `Active`
     badge on the current row, and the quiet `Remove` word on the trailing edge. P0.
   - Active row: `accent-surface` fill plus a 2px `accent` inset left edge; inactive rows take
     `row-hover`. The row is layout only; the focusable button carries `aria-current="true"`.
3. `region_add` — the field label `GitHub repository URL` over one row: the 28px URL input and the
   outline `Save URL` submit. No raised band. P1.
4. `region_cloning` — one 12px muted line naming the URL while a clone runs; it sits above the
   form so the pending work is read before the control that would duplicate it. P2.

The scope line (`scope_identity`) renders only when no row can state the scope: a read-only page
(`editable` false), no saved targets and no remote target, or an active target missing from the
list. When a saved target is active and listed, its row is the single statement of the scope. When
the served checkout is active with saved targets present, `row_served` states it.

## Journey mapping

- J1: `row_saved` list + `active_word`; the active row is the scope statement.
- J2: `region_add`; a refused save renders the shared `CommandNotice` directly under the form.
- J3: each `row_saved`'s `Remove`.
- J4: `row_served`, first row, in the same grammar as the scope it returns to.

## Significance mapping

- P0: `scope_rows` and `scope_identity` share one region; one of the two always names the scope on
  the first screen. `active_word` marks it.
- P1: `row_served`, `region_add`, and `remove_word` are visible in the same panel, below or beside
  the rows; none is behind a disclosure.
- P2: `region_cloning` renders only while a clone runs.
- Dropped: `kind_badge`, `saved_count`, `dropdown_label`, `footer_return` as a separate row.

## Primary action

One primary action per state: switching the scope. It is a row press, never a filled button; the
page header keeps the only filled primary (`Discover project` / `Re-discover`).

## State coverage

- Empty (no saved targets, served checkout active): the scope line names the checkout and the form
  renders; no empty list frame and no count.
- One saved target, active: one row, `Active` badge, `Remove`; no scope line.
- Many saved targets: rows stack newest first; the list grows inside the page's scroll region and
  draws no inner scrollbar.
- Cloning: the cloning line names the URL; every scope control is disabled with the refusal title.
- Refusal (run active, clone running, disconnected): all scope rows and `Remove` carry `disabled`
  and the concrete refusal in `title`; the server's message renders in the shared notice region.
- Error (a failed clone or save): the previous scope stays active; the typed URL stays.
- Long URL: the row ellipsizes with the full URL in `title`; the row height never grows.
- Permission-denied / not connected: the same disabled treatment with `Not connected` in `title`.

## Responsive order

The strip is inside the shell's mode body, and the supported viewport is at least 1024×720; no
mobile scale exists. Below 1024 the viewport guard replaces the workspace. At 1024 the row URL
ellipsizes and the trailing `Remove` never wraps; the served row's word and project name truncate
the project name first.

## Rationale

- One list instead of a dropdown plus a list: the dropdown could not carry `Remove` and repeated
  every URL one line above the row that already held it.
- The served checkout is a row, not a footer button: the scope choices share one grammar, and the
  return sits beside the state it changes instead of on a detached footer line.
- The active row is the scope statement, so the panel states the repository once.
- The form is a label and one row on the panel surface: one field does not need its own frame.
