# Delivery mode labels — structure

## Regions

One sidebar group, top to bottom:

1. Group head `Delivery mode` (overline, unchanged).
2. One activation row, `[merge label] [track] [pull-request label]`, full width of
   the group, 26px tall, 3px 6px padding.
3. Optional `Saving…` line (11px muted).
4. Optional availability reason (11px muted), disabled checkout only.
5. Optional refusal message (11px, `role="alert"`).
6. Shared transient save note (unchanged component, `delivery.mode` scope).

## Order and alignment

- Left label right-aligned toward the track, right label left-aligned away from it,
  so both names hug the switch and the row reads as `A ⇄ B`.
- Labels share the free width evenly (`flex: 1`), the track keeps its fixed 26px.
- Active label: `foreground` at 500 weight. Inactive label: `muted-foreground` at
  400. The track state reinforces the same fact.

## State coverage

- **Enabled, merge:** left label active, thumb at the leading edge, `aria-checked=false`.
- **Enabled, pull request:** right label active, thumb at 14px, `aria-checked=true`.
- **Pending:** active side flipped optimistically, `Saving…` visible, row still
  focusable; a second activation dispatches nothing.
- **Saved:** shared success note, then it disappears on its own.
- **Refused:** active side restored to the server's mode, refusal message visible,
  no success note.
- **Disabled harness source checkout:** both labels stay readable at 45% opacity,
  availability reason visible, no saving line, no success note.
- **Narrow container:** labels ellipsize; at the default 300px sidebar and 1024×720
  viewport both labels fit whole (verified).

## Accessibility

- One native button, `role="switch"`, `aria-checked` = pull-request active.
- Explicit `aria-label` `Delivery mode: <active name>` so the accessible name states
  the state rather than concatenating both visible labels.
- `title` keeps naming the mode one activation switches to.
- Keyboard: focus ring (2px `ring`) and Enter/Space activation via the native button.

## Rationale

I2 is P0, so both names live in the row's first screen rather than a tooltip.
I1/I3 stay because they are the setting's state; I4–I7 keep their existing placement
under the row so no new container appears.
