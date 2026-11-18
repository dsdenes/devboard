# Discover skill header — content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| C1 | Relative path `<skill>/SKILL.md` | `activeSkill` | J1–J3 | Confirms which file the panel shows | yes | The only on-page file identity; the page title is a label, not a path |
| C2 | State word (`Not generated yet`, `generated`, `edited`, `Live file missing`) | `discover.skillState(activeSkill)` | J1–J3 | Tells whether the live file matches the baseline, is gone, or does not exist yet | yes | One word with a state dot; it qualifies the body text |
| C3 | Skill file text | `discover.skillText(activeSkill)` | J1, J3 | Reads the policy, and reads the generated baseline while the live file is missing | yes | The reason the page exists; rendered read-only |
| C4 | Pending notice | `skillState === "pending"` | J2 | Explains why the body is empty and names the Start control above | yes | An unpublished file is not a missing one and must not read as an empty file |
| C5 | Page title (`Naming Conventions`, …) | `skillTab.label` | J1–J3 | Orients the developer inside Discover | yes | It names the policy, not the file; it stays in the page header |
| C6 | Sidebar `edited` / `missing` flag | `sidebar` skill rows | J1 | Chooses a skill to open | yes | Navigation state, outside this panel; not repeated as a badge |
| C7 | Purpose sentence | Generated skill description | — | Explains the policy | no | The body and the generated skill carry it; prior operator feedback removed it |
| C8 | State badge | — | J1 | Repeats C2 as a pill | no | C2 already renders as the state pill; prior feedback removed the second badge |

## Conflicts and resolutions

- C2 state word vs C6 sidebar flag:
- Winner: both, in different scopes.
- Why: the sidebar flag is navigation state across skills; the header word is the open file's
  condition. Neither repeats the other's context, so the header never adds a badge.
- Page title vs relative path:
- Winner: both, in different regions.
- Why: the title names the policy; the path names the file. They answer different questions.

## Removed candidates

- Purpose sentence: removed by the prior operator feedback and not required by a journey.
- State badge: duplicates C6 and conflicts with that same feedback.
