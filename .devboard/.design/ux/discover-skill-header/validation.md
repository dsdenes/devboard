# Validation

- Issue: #2184, aligning this packet with the panel the product ships. The header's earlier
  redesign landed in #997, and the editor that redesign served was removed in `1b89bc1e`.
- Page: Discover skill panel, `/` with Discover mode and the `testing-strategy` tab.
- Source of truth read for this revision:
  - `.devboard/client/lib/components/DiscoverWorkspace.svelte` — `skillPanel`, plus the derived
    `skillState`, `skillStateTone`, and `skillStateLabel`.
  - `.devboard/client/lib/discover.svelte.ts` — `skillState(name)`, which maps no published entry
    to `pending` and a published entry with no live file to `missing`, and `skillText(name)`,
    which falls back from the live bytes to the generated baseline.
  - `.devboard/client/app.css` — the `.discover-skill*` rules.
- Command: `rg` over the A2UI stream, the wireframe, and this directory for the removed store
  fields, the removed control labels, and the removed draft-state wording exits 1 with no match,
  so no file here names a field, control, or state the client and server do not have.
- States, in the values the panel renders: `pending` states `Not generated yet` on the muted
  tone; `generated` states `generated` on the success tone; `edited` states `edited` on the
  warning tone; `missing` states `Live file missing` on the error tone. The dot is
  `aria-hidden` in all four and the word carries the meaning.
- Body, in the values the panel renders: the live file's bytes in one read-only `<pre>` with
  `aria-label="<skill> skill text"`, the generated baseline in the same `<pre>` while the live
  file is missing, and the pending notice instead of the `<pre>` for `pending`.
- Journeys exercised, re-read against the shipped markup rather than captured again: J1 reads the
  page title, the path, the state word, and the body; J2 reads `Not generated yet` and the notice
  that names the Start control above; J3 reads `Live file missing` and the baseline the body
  falls back to. No journey writes, so no journey has a failure route in this panel.
- Surface values, read from `app.css`: a 44px `.discover-skill__header` on `--surface-raised`
  with a `--border` bottom edge, a 6px state dot inside a 999px pill at 11px/600, the path chip
  ellipsizing first with the full path in its `title`, and a 12px mono `<pre>` that scrolls inside
  the pane. These replace the earlier packet's 34px-row and action-group measurements.
- History, not current evidence: the retained `after-*.webp` and `before-clean-1440-light.webp`
  frames from #997 capture the raised band and the state mark. The frames that also show the
  removed action group describe a surface the product no longer has, and this revision does not
  reuse them as evidence for the current panel.
- Screenshots: no new capture. The change touches only files under `.devboard/.design/`, so the
  client and server are byte-identical to the base revision and a fresh capture would repeat the
  shipped rendering rather than verify this revision.
- Not run: no client build, typecheck, unit suite, or browser run, because this change edits no
  client or server source and produces no bundle.
- Verdict: pass for the packet's conformance with the shipped panel. The page renders identity,
  one state word with its dot, and a read-only body, and it renders no action group.
