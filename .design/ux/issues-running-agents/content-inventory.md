# Issues overview — running agent panel content inventory

Scope: one strip of the running-agent list, its local header, and its empty state. The shipped
row was treated as evidence, not a constraint: every item was re-asked whether its removal costs a
declared journey.

| ID | Information | Source | Journey | Enables decision/action | Keep? | Reason |
|---|---|---|---|---|---|---|
| C1 | Issue number (`#2235`) | `agents[].issueNumber` | 1, 2, 3, 4, 5 | Identifies the row against the queue and the issue tracker | Keep | Primary key; fixed 44px mono column so titles align |
| C2 | Issue title | polled queue, `issueTitle()` | 1, 2, 4, 5 | Confirms this is the issue the operator means | Keep | One line with ellipsis; full title in the row tooltip |
| C2b | Fallback title `Issue <n>` | `issueTitle()` fallback | — | None: it repeats C1 word for word | Drop | A titleless tracker read renders no placeholder; the number keeps row identity and the select control's accessible name names the issue |
| C3 | Per-row `running` badge | hard-coded | — | None: the panel is the running list and the Automation facts count them | Drop | Already absent; no row repeats a state word |
| C4 | Elapsed run time | `agents[].startedAt` + clock | 3 | Whether an agent has been stuck long enough to stop | Keep | `mono-small`, tabular, right-aligned, muted; ticks while visible |
| C5 | Question waiting | `agents[].question` | 2 | Which agent is blocked and needs the operator | Keep | `needs answer` warning badge, words plus colour, only when true |
| C6 | Run identifier | `agents[].runId` | — | Nothing on this panel: the issue number already selects the run | Drop | The output pane and Runs page own run identifiers |
| C7 | ACP pid, argv, cwd | `agents[].acp` | — | Diagnostics only; not a decision the operator makes here | Drop | Never rendered in the panel |
| C8 | Link to the tracker issue | `queue[].url` | 1, 5 | Opens the issue's tracker entry from the overview | Keep | The output pane renders no issue link, so the row's issue number is the only route from a running agent to its tracker issue |
| C9 | Running count | `agents.length` | 3 | Whether any agent runs at all | Keep | The Automation facts row states `Agents · N running`; the panel header carries no second count, only the needs-answer badge (C5) |
| C10 | Empty state | `agents.length === 0` | 1 | Explains why the panel has no rows | Keep | Centered icon, `No agents running`, and one line stating what appears here |
| C11 | Per-row status colour | — | — | Nothing: the row is not a status view | Drop | The selected tint marks position; colour never states a state |
| C12 | Per-row close command | `agents[].issueNumber` | 4, 5 | Closes a stuck agent's issue as not planned and stops its run | Keep | The row's third control, on the strip's trailing edge; disabled while the connection is closed or the close is in flight |
| C13 | Worker version | `agents[].harnessVersion`, else the run's | 3 | Which harness version runs the agent, when behaviour differs by version | Keep | Visible `mono-small` muted beside the elapsed value, joined by a `·`; never hidden in a tooltip |

Rules applied:

- The panel header already names the subject (`Running agents`) and the Automation panel states
  the fleet count, so the header repeats neither.
- The title is the only variable-length text; it owns the flexible column and truncates rather
  than resizing the number, meta, or close columns.
- The version is one fact per row and stays visible, because the contract requires every running
  task to name its owning worker version; the row joins it to the elapsed value with one
  separator instead of two competing labels.
- The close word stays visible at every width; it is not hidden behind row hover, so a destructive
  action never appears from nowhere.
