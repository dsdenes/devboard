# Flow commit changes — content inventory

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| C1 | Short commit sha | `checkpoint.commit` | 1, 2, 3 | Identifies the commit under review | yes | The sidebar row and the commit header must name the same commit. |
| C2 | Commit message | `checkpoint.summary` | 1, 2, 3 | Says what the commit intended | yes | The diff alone does not explain the intent. |
| C3 | Commit time | `checkpoint.timestamp` | 1, 2 | Orders the commit among others | yes | The commit history is the review's timeline. |
| C4 | File changes: path, status, insertions, deletions, diff | `checkpoint.files` | 1, 2 | Shows what the commit actually changed | yes | This is the surface's reason to exist. |
| C5 | File count | `checkpoint.files.length` | 1, 2 | Sets the scope of the review before scrolling | yes | One summary line earns its place above a long stack. |
| C6 | Forge commit link | `checkpoint.commitUrl` | 3 | Opens the authoritative commit page | yes | The local view is a projection; the forge is the source. |
| C7 | Verification status, command, output, CI link | `checkpoint.verification`, `command`, `output`, `ciUrl`, `checksUrl` | 3 | Decides whether to trust the commit | yes | The commit is a verified unit, not only a diff. |
| C8 | Purpose explanation: deterministic local check, not an LLM review or CI gateway | Static copy | 3 | Prevents misreading the verification badge | yes | The distinction is not obvious from the word `passed`. |
| C9 | Diff layout toggle | Page state | 1 | Switches unified and side-by-side | yes | Dense diffs need both readings (existing behavior). |

## Conflicts and resolutions
- A commit's own diff versus the session-wide Changed files diff:
  - Winner: the commit diff on the commit page.
  - Why: the user asked for what that commit changed; the session-wide diff keeps its own
    Changed files surface and stays the cumulative view.
- The recorded `files` count in `checkpoints.jsonl` versus the commit's actual file set:
  - Winner: the commit read from git.
  - Why: the sidecar count is agent-reported display metadata; the diff body and the count must
    agree.

## Removed candidates
- A duplicate `Files` definition row: the Changes panel header carries the same count directly
  above the file stack.
- A separate file picker or selected-file pane: the chosen presentation stacks every file diff, so
  no selection state is needed.
- A character or line total across the commit: the per-file counts already answer the review
  question.
- A commit author or body: the Flow checkpoint records neither, and no journey needs them.
- A revert or checkout action: the surface is read-only.
