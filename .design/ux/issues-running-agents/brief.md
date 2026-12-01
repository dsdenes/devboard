# Issues overview — running agent panel brief

Issue: #2235, redesign the Issues overview's second side panel — the running agent list — because
the shipped strip does not hold together: the selection band stops before the close command, six
rows repeat one harness version and six outlined `Close` pills, and a row with no tracker title
repeats its own issue number (`#2233  Issue 2233`). This brief covers that panel only.

## Page identity

- Route: `/`, client-only Issues mode at its Overview page. The mode rail is the entry; the
  Issues tab remembers the last Issues page in `localStorage`.
- Visible identity: eyebrow `Issues`, page title `Issue automation`, the repository as
  `owner/repo`, and the lifecycle badge.
- Auth/role: local operator of the running dashboard. No account model.
- Entry points: mode rail `Issues` (Alt+2), command palette, or a restored layout.

## Primary goal

Resume watching one running agent before it finishes or stalls. The panel is the fastest route
from the overview to one agent's output and question, so a row must name the issue precisely and
stay one clickable strip.

Observable success signal: clicking a row's select control switches the adjacent output pane to
that run, and the selected strip stays identifiable when the operator returns.

## Secondary goals

- Spot an agent that is waiting on an answer without opening every row.
- Compare how long the running agents have been working, and which harness version each owns.
- Close an issue the operator no longer wants implemented without leaving the overview.

## Arrival context

- The operator arrives after starting or checking the Issues worker. They know the repository
  and roughly which issues were open.
- They carry the page state: lifecycle word, running count, queue size, keep cooldown and run
  count in the Automation panel directly above.
- Device: desktop, at least 1024×720; below 1100px the two overview columns stack and the panel
  moves under the Automation panel.
- Urgency: high when an agent waits on a question, low otherwise. Titles are long, operator
  authored sentences that carry the whole request, so truncation is normal. The tracker read can
  return a running issue with no title, so a row must also work titleless.

## Relationship to other pages

- Upstream: the Issues worker state (`agents[]`) and the polled queue supply each row.
- Downstream: a row selects the output pane beside it; the Agents page and the run detail carry
  the same agent identity.
- Loop: answering a question in the output pane returns the agent to work; the overview row keeps
  its elapsed time and drops the answer mark.
- State left behind: the selected run, not a workspace tab.

## User journeys

1. **Open a running agent.** Trigger: the operator needs one issue's output. Steps: scan the
   list, match `#number` and title, click the select control. Success: the adjacent output pane
   names `#number` and the title. Failure: no agents → one centered empty state; a row with no
   tracker title keeps its number and meta and renders no duplicate placeholder. Recovery: the
   Agents page lists every running agent as a card.
2. **Find the blocked agent.** Trigger: the worker has not advanced. Steps: scan the meta group
   for the `needs answer` badge, select that row, answer in the output pane. Success: the badge
   disappears on the next state push. Failure: two agents blocked → both rows carry the badge;
   colour never alone, the words stay.
3. **Judge how long work has been running.** Trigger: deciding whether to stop a stuck agent.
   Steps: read the elapsed value at the row's right edge, compare across rows. Success: every
   row shows a compact mono duration that ticks while the overview is open, and its tooltip names
   the start clock. Failure: malformed start time → the raw value renders instead of a duration.
4. **Close a running issue.** Trigger: the operator does not want the issue implemented. Steps:
   point at the row, click `Close`. Success: the tracker answers and the control settles. Failure:
   a refusal reports the reason and releases the control for a retry. Recovery: the word stays
   disabled until the queue drops the issue.
5. **Keyboard scan.** Trigger: the operator drives by keyboard. Steps: Tab reaches the tracker
   anchor, the select control, and `Close` in that order; the focus ring is visible; Enter or
   Space runs the control. Success: focus order follows the sorted list; the empty state is not
   focusable.

## Non-goals

- Starting, pausing, stopping, or answering from this panel. Those controls stay in the Automation
  panel and the output pane.
- Listing finished agents, run history, or per-agent activity in this panel.
- Changing the page header, the Automation panel, or the Agents page.

## Assumptions (inferred from code)

- `agents[]` is already sorted by issue number in the client store; the list keeps that order.
- `startedAt` is an ISO timestamp; the UI owns the elapsed presentation.
- A question mark is per-agent (`question !== null`) and arrives with the state push.
- The queue can omit a running issue's title; the fallback title is not information the operator
  did not already read in the issue number.
