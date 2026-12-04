# Flow commit changes — UX brief

## Identity
- Route: `/` → Flow mode → Commits group → one commit tab.
- Title: `<short sha> <commit subject>`.
- Auth/role: local operator of one repository; no roles or remote accounts.
- Entry points: a commit row in the Flow sidebar's Commits group, and the command palette's
  `flow.checkpoint.open.<id>` command.

## Goal
- Primary goal: read what one commit changed, in the same diff renderer the Changed files and
  decision views already use, without leaving Flow mode.
- Success signal: every file the commit touched is visible with its path, status, insertion and
  deletion counts, and its unified or side-by-side diff; a commit that touched nothing states that
  instead of rendering an empty surface.
- Secondary goals: confirm the commit's message, time, forge page, local check, and verification
  result; move from one commit to another through the sidebar.

## Arrival context
- What the user knows: the implementation agent committed a coherent unit and the sidebar lists
  that commit by short sha and subject.
- What they carry in: the intent to inspect the code change itself, not the session-wide change.
- Prior page/state: the Implementation page, another commit, a file diff, or a decision.
- Device/network assumptions: desktop browser at 1024×720 or wider; one local dashboard.
- Urgency: medium; review happens while the implementation runs or after it stops.

## Relationship to other pages
- Upstream: Flow sidebar Commits group and the command palette.
- Downstream: the operator may accept, refuse, or discuss a decision after reading the commit, or
  return to the Implementation page.
- Loops: the agent commits → the sidebar lists the commit → the operator reads its changes → the
  agent continues with steering.
- State left behind: only the open tab and the chosen diff layout; the commit is read-only.

## Journeys

### Journey 1 — Read what a commit changed
- Trigger: a commit appears in the sidebar after the agent records it.
- Steps: open the commit row; read the message and changes; scan each file header; read the diff.
- Decision points: skip a file whose status is familiar; switch one file to side-by-side; leave.
- Success: the commit's own file set and diffs render under the commit metadata.
- Failure routes: the commit has no files (merge or empty commit) → the page states no changed
  files were recorded; an omitted file keeps the existing binary/large/unreadable message.
- Recovery: reopen the commit after the next frame or after the agent commits again.
- Exit: back to the Implementation page, another commit, or a decision.

### Journey 2 — Compare a commit with the session-wide change
- Trigger: the operator wants to know which commit introduced a file they saw in Changed files.
- Steps: open the commit rows in order; read each commit's own file list; return to Changed files
  for the cumulative diff.
- Decision points: stay in the commit tab or open the file's cumulative diff tab.
- Success: a commit shows only the change it introduced, never the running total.
- Failure routes: the sidebar entry disappears when the session is replaced → the page states the
  commit is no longer listed.
- Recovery: reopen Flow mode on the current session.
- Exit: the chosen surface.

### Journey 3 — Verify how the commit was checked
- Trigger: the operator is deciding whether to trust the commit.
- Steps: read the changes, then the Verification panel's status, command, and output; follow the
  forge or CI link.
- Decision points: follow the external link or keep reading the local record.
- Success: the verification state and its local command/output are visible beside the changes.
- Failure routes: no command, no output, or no forge link → each keeps its existing explicit
  message.
- Recovery: retry the commit later after the branch is pushed.
- Exit: the Implementation page or an external forge page.

## Non-goals
- Writing, amending, reverting, or checking out a commit.
- Per-line comments, viewed checkboxes, review state, or expandable unchanged context.
- Replacing the Changed files list or its session-wide diffs.
- Changing the decision detail, its selected-file diff, or the File diff tab.
- Changing verification, pull request, or steering behavior.
- A separate commit page outside Flow mode.

## Assumptions
- A checkpoint is one commit; its changed files are the commit's parent-to-commit diff.
- The server owns the commit file list and diffs; the page never shells out or fetches git itself.
- A merge commit that introduces no diff shows the empty changes message rather than a broken body.
