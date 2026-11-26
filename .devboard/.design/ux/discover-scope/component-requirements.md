# Discover scope strip — component requirements

Scope: `section.panel.discover-scope` in `DiscoverScopeStrip.svelte`. No new Svelte component, no
token change, no OpenUI or Storybook mutation. Catalog check: `openui.json` lists `Button`,
`IconButton`, `Input`, `PageHeader`, and `StageTrack`; a panel, a scope list, and its rows are page
composition, so they reuse the shipped primitives with page CSS. Because no design-system artifact
is mutated, no designmd research receipt is required.

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Panel shell | Reuse `.panel`, `.panel__header`, `.panel__body` | none — page primitives | n/a | `remoteAvailable`; `editable` | `<section aria-label="Discover scope">` equal to the header `h2` | `surface`, `border`, `foreground` |
| Scope line | Page CSS `.discover-scope__name` | none — text line | n/a | Long URLs; missing repository; served checkout | One line, ellipsized, full value in `title` | `foreground`, `mono` |
| Scope list | Page CSS `.discover-remote__list` on `ul`/`li` | none — list row, not a catalog component | n/a | Zero, one, many rows; newest first; long URLs | `ul aria-label="Scope choices"`; 28px rows; one focusable control per row | `border-subtle`, `row-hover`, `accent-surface`, `accent` |
| Served row | Reuse the bare `Button` in `.discover-remote__choose` | `Button` (`bare`) | `stories/design-system.stories.ts` covers the primitive | Active while `remoteTarget === null`; disabled while a change is refused | Accessible name names the checkout; `aria-current="true"` while current; global 2px `ring` | `muted-foreground`, `foreground` |
| Saved row | Reuse the bare `Button` in `.discover-remote__choose` | `Button` (`bare`) | same primitive story | `retained[].url`; active URL; disabled per refusal | Accessible name `Switch to <url>`; visible URL contained in the name; `aria-current` while current | `muted-foreground`, `foreground` |
| Active word | Reuse `.badge` with `data-tone="accent"` | none — shipped page primitive | n/a | Exactly one row | Text states the state; the focusable control carries `aria-current` | existing badge tones |
| Remove word | Reuse `CommandButton` ghost `sm` in `.discover-remote__remove` | `Button` (`ghost`, `sm`) | same primitive story | URL in `data-url`; refused state | Accessible name `Remove`; quiet destructive hover/focus | `muted-foreground`, `error`, `error-surface` |
| Add form | Reuse `Input` and `Button` outline; page CSS `.discover-remote__form` | `Input`, `Button` | same primitive stories | Draft URL; busy latch; refused save | Visible `<label for>` names the field; submit title names the refusal | `border-strong`, `background`, `foreground`, `muted-foreground` |
| Cloning line | Page CSS `.discover-remote__cloning` | none — text line | n/a | `cloning.url` | Plain text with the shared inline-code chip | `muted-foreground` |
| Refusal notice | Reuse `CommandNotice` and the shared notice region | none — shipped primitive | n/a | Save ceiling; server refusal | `role="status"` from the primitive | `warning-surface`, `warning` |

## Data the strip must survive

- Zero saved targets, served checkout active: scope line plus form; no list frame, no count.
- One saved target, active: one row with `Active` and `Remove`; no scope line.
- Many targets: rows stack; no inner scrollbar cap.
- Long URL (2048-byte bound): `.discover-remote__url` ellipsizes with a full-value tooltip.
- Missing repository on the served checkout: `baseName(connection.projectPath)` or
  `served checkout`, never an empty line.
- Active remote target missing from `retained`: the scope line names it; the served row still
  returns.
- Cloning, active run, run-all, disconnected socket: every scope control disabled with the
  concrete `title`; the refused save keeps its typed URL.
- Light and dark themes: every color is a role token; no literal color.

## Accessibility

- Rows are layout only; the focusable control is the button that selects the scope, and the row
  carries no click handler.
- `Remove` is a separate control after the select button, never nested inside it.
- `aria-current="true"` marks the active select button, so the selection is announced by the
  control, not by the surrounding `div`.
- Disabled controls carry the refusal in `title`; the same message renders in the notice region.
- Focus is the global 2px `ring` on every button; the list never clips it because rows have no
  overflow hidden (only the list frame does, and the outline draws inside the row's control).
