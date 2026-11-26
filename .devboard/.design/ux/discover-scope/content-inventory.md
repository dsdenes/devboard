# Discover scope strip — content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| scope_identity | The active scope's URL or the served checkout's project | `discover.remoteTarget.url`, `discover.repository`, `connection.projectPath` | J1, J4 | Trust that every page reads this repository | keep | The strip exists to answer it |
| scope_rows | One row per saved target, newest first | `discover.retained[].url` | J1, J3 | Switch or remove that target | keep | The only list of targets |
| served_row | The served checkout as the base scope | `scopeName`, `discover.remoteTarget` | J4 | Return to this checkout's artifacts | keep | Names the served scope and owns the return |
| active_word | Which row the page follows | `project.url === discover.remoteTarget?.url`, `remoteTarget === null` | J1 | Read the scope at a glance | keep | State as a word, not colour alone |
| remove_word | Remove one saved target | `project.url` | J3 | Delete that one target | keep | Per-row action, quiet by default |
| add_field | The URL field and `Save URL` | `discover.remoteUrl` | J2 | Save a new target | keep | Only way to add a target |
| cloning_line | The URL a clone is reading | `discover.cloning.url` | J2 | Know why the scope has not changed yet | keep | Transient progress, P2 |
| kind_badge | `Saved target` / `Served checkout` | target kind | J1 | None beyond the identity itself | drop | The active row and the served row already name the kind |
| saved_count | `<n> saved` | `discover.retained.length` | J3 | None; the rows are visible | drop | Count of a visible list is a decorative number |
| dropdown_label | `Saved target` over a dropdown | literal | J1 | Name a select | drop | The dropdown duplicated the rows it sat above |
| footer_return | `Clear` on its own right-aligned row | literal | J4 | Return to the served checkout | drop | Moved onto the served row, beside the state it changes |

## Deduplication decisions

- The active URL was stated three times: the scope line, the single-option dropdown, and the active
  row. The row list is the source of truth; the scope line renders only when no row can state the
  scope (a read-only page, no saved targets, or an active target missing from the list).
- The words `Saved target` were stated twice: the header badge and the dropdown label. Both are
  removed; `Active` on the row is the one state word, and the served row states the other kind.
- The saved count is removed because the list is always rendered in full when it exists.
- The raised band around the form was a container with no information; the form keeps its field
  label, input, and submit only.
