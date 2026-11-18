# Discover skill header — structure

## Observed defect

The shipped header row once had no surface of its own: it shared the panel's `surface`, so the
file identity and the body met through one hairline with nothing marking the row as the panel's
chrome. The row was a nearly empty strip whose only signals were the far right state cluster, and
nothing but a small grey word distinguished one condition of the file from another at a glance.
The raised band and the state pill below are the answers that survived; the editing controls an
earlier revision of this packet designed were removed from the product in `1b89bc1e`, so this
packet specifies the read-only panel only.

## Regions

| Order | A2UI ID | Region | Journey | Items | Priority |
|---|---|---|---|---|---|
| 1 | region_header | Panel chrome bar, one 44px `surface-raised` row | J1–J3 | C1, C2 | P0 |
| 2 | region_identity | Leading group: mono chip `<skill>/SKILL.md` | J1–J3 | C1 | P1 |
| 3 | region_state | Trailing pill: 6px state dot and one state word | J1–J3 | C2 | P0 |
| 4 | region_body | Read-only `<pre>` of the skill text, or the pending notice | J1–J3 | C3, C4 | P0 |

The page title above the panel is unchanged; it is outside this element and keeps the policy name.

## Primary action

- Action: none. The panel is read-only and holds no control.
- Why: the product removed the skill editor, so every mutation of a skill file happens outside
  this page; a control here would act on store fields that no longer exist.
- Where it lives: nowhere in the panel. Generating a never-generated or deleted file belongs to
  the Discover agent Start control above the panel, which C4's notice names.

## State coverage

- `pending`: `Not generated yet` on the muted tone; the body is the pending notice
  (`No Discover agent has generated this file yet. Start the agent above to create it.`) and no
  file text exists.
- `generated`: `generated` on the success tone; the body is the live file's bytes.
- `edited`: `edited` on the warning tone; the body is still the live file's bytes, because the
  live file is what the reader acts on and the sidebar owns the "differs from baseline" flag.
- `missing`: `Live file missing` on the error tone; the body is the generated baseline that
  `discover.skillText` falls back to, so the policy stays readable.
- Long path: one line with ellipsis inside the chip and the full path as its `title`.
- Narrow: the path truncates with its full-path tooltip; the state pill never shrinks, so no
  state word is clipped.
- Loading: no separate state; the panel renders once the skill record arrives.

## Responsive order

- Desktop: path on the leading edge, state pill on the trailing edge, one 44px row.
- Narrow or over-wide sidebar: the path truncates first; the state pill keeps its size and stays
  on the row, so the row never wraps.
- Mobile: no layout below 1024×720; the viewport guard replaces the workspace.

## Rationale

- Grouping: the path is identity and the state qualifies the body, so identity leads and the
  state trails. This follows the shipped Flow goal and Decision board headers without adding a
  badge the operator feedback rejected.
- Chrome: the `surface-raised` band is the documented level-2 surface for panel sub-headers, and
  the 44px row gives the path chip and the state pill room instead of a 1px margin.
- State mark: the 6px dot repeats the shipped Discover run header and status-bar grammar; the
  word still carries the meaning, so the dot adds a scannable cue without a second label.
- Alternatives rejected: a badge pill duplicating the state word (contradicts prior feedback), a
  44px row with an action group (there is no action), two lines (the crowding the earlier run
  removed), and a larger path size (the `panel-title` step is the panel-header token).
