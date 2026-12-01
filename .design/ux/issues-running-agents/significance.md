# Issues overview — running agent panel significance inventory

Scores follow the skill formula:
`score = 20 × (0.35·goal + 0.25·action + 0.15·frequency + 0.15·unique + 0.10·risk)`.

| ID | Information | Goal 0–5 | Action 0–5 | Frequency 0–5 | Unique 0–5 | Risk 0–5 | Score 0–100 | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---|---|---|
| C1 | Issue number | 5 | 3 | 5 | 4 | 3 | 84 | P0 | Leading fixed column, mono |
| C2 | Issue title | 5 | 4 | 5 | 5 | 2 | 89 | P0 | Flexible column, one line, tooltip |
| C3 | Question waiting | 5 | 5 | 2 | 5 | 5 | 91 | P0 | Leads the trailing meta group as a warning badge |
| C4 | Elapsed run time | 3 | 3 | 4 | 5 | 4 | 71 | P1 | Trailing meta, muted tabular mono |
| C12 | Close command | 2 | 4 | 1 | 4 | 5 | 58 | P2 | Trailing quiet destructive word, always visible |
| C13 | Worker version | 2 | 2 | 4 | 3 | 2 | 48 | P2 | Trailing meta, muted mono beside elapsed |
| C9 | Running count | 3 | 2 | 5 | 2 | 2 | 58 | P2 | Automation facts row owns it; panel header omits it |
| C10 | Empty state | 3 | 2 | 1 | 5 | 2 | 50 | P2 | Centered compact stack |

Dropped after scoring: fallback title `Issue <n>` (C2b, duplicates C1), per-row `running` word
(C3, no goal/action value), run id (C6, owned by other surfaces), ACP details (C7, diagnostics),
per-row status colour (C11, no word behind it).

The order follows the score: identity first, then the flexible title, then the facts that change
the operator's next action. The question signal outranks elapsed time and therefore leads the
trailing meta group where a blocked row is noticed during a scan; elapsed and version share one
mono line, and the close command closes the strip so the band never splits.

## Redesign decision this round

The shipped panel keeps the same information but the strip reads as three unrelated pieces: the
selection tint ends before `Close`, six rows repeat one version as a third label, and six resting
outline pills compete with the row text. The redesign changes presentation, not the information
model: one strip owns the whole hover and selection band; the version and elapsed value become one
joined mono fact; `Close` is the strip's quiet trailing word; a titleless row draws no duplicate
placeholder; the empty state takes the shared centered empty pattern.
