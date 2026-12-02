# Delivery mode labels — research receipt (2026-12-02)

## designmd MCP

Not available in this session: no `designmd` MCP server is mounted, so
`mcp__designmd_search_design_kits` and `mcp__designmd_get_design_kit` could not be
called. No design-kit artifact was downloaded or introduced.

## Evidence used instead

- `DESIGN.md` **Delivery mode switch** entry and its tokens (`foreground`,
  `muted-foreground`, `accent`, `accent-surface`, `border-strong`, `ring`).
- `openui.json` catalog (`button`, `text`, `switch`).
- `client/lib/components/Sidebar.svelte`, `client/app.css` sidebar geometry.
- `client/lib/delivery.svelte.ts` state machine (shown/pending/error/disabled).
- The sibling `role="switch"`-free sidebar rows for spacing and label treatment.

## Consequence

The change reuses existing primitives and tokens; it adds no new design-system
artifact. `DESIGN.md`'s Delivery mode switch entry is updated to match the shipped
row. The designmd research check is reported as unverified.
