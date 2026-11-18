# Discover skill header — significance inventory

| ID | Information | Goal 0–5 | Action 0–5 | Frequency 0–5 | Unique 0–5 | Risk 0–5 | Score 0–100 | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---:|---|---|
| C2 | State word | 5 | 5 | 5 | 5 | 3 | 94 | P0 | One word with the dot, on the trailing edge |
| C3 | Skill file text | 5 | 2 | 5 | 4 | 4 | 88 | P0 | Read-only body, monospace |
| C1 | Relative path | 4 | 2 | 5 | 5 | 2 | 73 | P1 | Mono identity on the leading edge |
| C4 | Pending notice | 3 | 2 | 2 | 5 | 2 | 62 | P1 | Replaces the body only for `pending` |
| C5 | Page title | 2 | 1 | 5 | 3 | 0 | 43 | P2 | Stays in the page header |
| C6 | Sidebar flag | 2 | 2 | 4 | 3 | 2 | 49 | P2 | Stays in the sidebar |
| C7 | Purpose sentence | 1 | 0 | 1 | 2 | 0 | 15 | drop | Removed |
| C8 | State badge | 1 | 2 | 4 | 0 | 1 | 32 | drop | Removed; duplicates C2 and C6 |

## Deduplication

- C2 and C8: kept C2 as the one state pill in the header; dropped the badge because C2 already
  renders as a pill and the prior operator feedback removed the second mark.
- C1 and C5: kept both; the title names the policy, the path names the file.
- C2 and C6: kept both; C6 is navigation state across skills, C2 is the open file's condition.
- C3 and C4: kept both; they are alternatives, never shown together.

## Notes

- Score is information importance, not visual size.
- The body text scores above the path because it is the reason the page exists; the path only
  confirms which file the body belongs to.
