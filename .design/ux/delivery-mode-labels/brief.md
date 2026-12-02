# Delivery mode labels — brief

## Page identity

Devboard mode shell, sidebar group `Delivery mode`, route `/`, host checkout. The
group is always visible in the sidebar and sits immediately above `Background agents`.

## Primary goal

Let an operator change what background families do with their change — merge into
`main` or open a pull request — while both choices stay readable at rest.

Observable success: the row shows `Merge to main` on the left, the switch track in
the middle, and `Open pull request` on the right; the active side is visually
distinct, and one activation flips the active side and persists the mode.

## Secondary goals

- The persisted mode, the `setDeliveryMode` command, the `project` frame fields, and
  every worker's read of the mode stay unchanged.
- The harness-source checkout still shows the row disabled with its availability
  reason.

## Arrival context

The operator is in the Devboard workspace, sees the sidebar, and wants to know what
the switch will do before touching it. Today only the active name is visible, so the
alternative has to be discovered from the tooltip.

## Relationship to other pages

The mode drives every background family's delivery step; the Delivery mode page and
the background-agent pages read the same setting. This group is the only place the
setting is written from the sidebar.

## User journeys

1. Read the current mode. Trigger: operator scans the sidebar. Steps: sees both
   option names with the active one emphasized. Success: knows both choices and
   which is active. Failure route: a disabled checkout also shows the reason.
2. Switch merge → pull request. Trigger: operator wants pull requests. Steps:
   activate the row once; the active side, `aria-checked`, and the thumb flip at
   once; `Saving…` appears; the confirming frame replaces it with the transient
   `Delivery mode saved: Open pull request.` note. Failure route: a refusal restores
   the previous active side and states the server's message.
3. Switch pull request → merge. Same as journey 2 in the other direction, including
   the keyboard path (focus + Enter/Space).
4. Disabled checkout. Trigger: the harness source checkout. Steps: the row is
   disabled, both names stay readable, and the availability reason sits under it.

## Non-goals

- No second row, no menu, no segmented list of independent buttons.
- No change to the delivery protocol, persisted value, or worker behavior.

## Assumptions

- The 300px sidebar holds both 12px labels without clipping; verified at 1024×720.
