# Delivery mode labels — component requirements

| Need | Decision | OpenUI entry | Storybook story | Data/state requirements | Accessibility | Token needs |
|---|---|---|---|---|---|---|
| Sidebar activation row with two visible option names around a switch track | **Modify** the existing `.sidebar-delivery` row in `Sidebar.svelte` + `app.css` | `button` (bare) — the row stays one `Button` | none (sidebar switch has no story today) | merge / pull-request; pending; refused; disabled checkout; long names ellipsize | `role="switch"`, `aria-checked`, `aria-label` = `Delivery mode: <active>`, native keyboard activation, 2px focus ring | `foreground`, `muted-foreground`, `background`, `border-strong`, `accent-surface`, `accent`, `secondary`, `ring` (all existing) |
| Option label | **Compose** from a `span` with `data-active` | `text` | — | active vs inactive; ellipsis when narrow | visible text, no separate control | `foreground` / `muted-foreground` |
| Switch track and thumb | **Reuse** unchanged | `switch` | — | merge (thumb left) vs pull-request (thumb 14px) | `aria-hidden` (state is on the row) | existing |
| Pending line, availability reason, refusal, success note | **Reuse** unchanged | `text` | — | as shipped | refusal `role="alert"`; note `role="status"` | existing |

No new component, no new token, no new dependency. `openui.json` already catalogs the
switch primitive; the row is a composition of existing primitives.
