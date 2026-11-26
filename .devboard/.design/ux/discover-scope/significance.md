# Discover scope strip — significance

`score = 20 × (0.35·goal + 0.25·action + 0.15·frequency + 0.15·unique + 0.10·risk)`

| ID | Information | Goal | Action | Freq | Unique | Risk | Score | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---:|---|---|
| scope_rows | One selectable row per saved target | 5 | 5 | 4 | 5 | 3 | 93 | P0 | main list, first region |
| scope_identity | The active scope's URL or project name | 5 | 5 | 5 | 5 | 4 | 98 | P0 | the active row; a line when no row can state it |
| served_row | Served checkout as the base scope | 4 | 3 | 2 | 5 | 2 | 68 | P1 | first row of the same list |
| active_word | Which row the scope follows | 4 | 3 | 5 | 4 | 2 | 74 | P1 | one `Active` badge on the current row |
| add_field | URL field and `Save URL` | 4 | 4 | 2 | 5 | 2 | 73 | P1 | one row under the list |
| remove_word | Remove one saved target | 3 | 4 | 2 | 5 | 4 | 70 | P1 | trailing quiet word on its own row |
| cloning_line | URL a clone is reading | 3 | 2 | 2 | 5 | 2 | 56 | P2 | one muted line, only while cloning |
| kind_badge | `Saved target` / `Served checkout` | 1 | 1 | 3 | 1 | 0 | 24 | P3 | drop |
| saved_count | `<n> saved` | 1 | 0 | 3 | 1 | 0 | 19 | Drop | drop |

## Reading the result

- The scope, its selectable rows, and the active word are the first screen: no scroll, no
  interaction, no tooltip required.
- The add form and the remove word are P1, visible in the same panel below the rows.
- The cloning line is P2: it appears only while a clone runs and never reserves space.
- Nothing earns a container of its own. The strip is one panel, one list, one form row; the rows
  are 28px and the form is two lines tall.
- `Active` appears exactly once. The scope identity appears exactly once per state: in the active
  row when the list can state it, in the line otherwise.
