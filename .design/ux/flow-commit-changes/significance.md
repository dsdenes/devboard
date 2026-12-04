# Flow commit changes — significance inventory

| ID | Information | Goal 0–5 | Action 0–5 | Frequency 0–5 | Unique 0–5 | Risk 0–5 | Score 0–100 | Priority | Decision |
|---|---|---:|---:|---:|---:|---:|---|---|---|
| C4 | File changes and their diffs | 5 | 5 | 5 | 5 | 3 | 96 | P0 | Full-width stacked diff directly under the commit metadata. |
| C1 | Short commit sha | 5 | 4 | 5 | 4 | 2 | 86 | P0 | Header title beside the panel name. |
| C2 | Commit message | 5 | 4 | 5 | 4 | 2 | 86 | P0 | First metadata row. |
| C7 | Verification status, command, output, CI link | 4 | 5 | 4 | 5 | 4 | 87 | P0 | Its own panel after the changes. |
| C3 | Commit time | 3 | 2 | 4 | 3 | 1 | 59 | P2 | Metadata row, not the first screen's focus. |
| C5 | File count | 3 | 2 | 4 | 2 | 1 | 53 | P2 | Changes panel header beside `Changes`. |
| C6 | Forge commit link | 3 | 3 | 2 | 3 | 2 | 59 | P2 | Metadata row; appears when pushed. |
| C8 | Purpose explanation | 2 | 2 | 2 | 4 | 3 | 52 | P2 | One muted paragraph in the Commit panel. |
| C9 | Diff layout toggle | 2 | 3 | 3 | 2 | 1 | 50 | P2 | One control above a multi-file stack, in the header for one file. |

## Deduplication
- C4 and C5: kept both; the count sizes the stack before the operator scrolls, while the diffs
  carry the paths and their own counts.
- C1 and C6: kept both; the short sha identifies the commit in the page, the link is the external
  authoritative source. The link text never repeats the sha.
- C3 and C2: kept both; time orders commits, the message explains intent.

## Notes
- Score is information importance, not visual size.
- The P0 pair C2/C4 is the page's reason; verification is P0 because an unreviewed commit is not
  the same decision as a verified one.
