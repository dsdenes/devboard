# Flow commit changes — validation

## UI/UX preflight
- `sh .../skill/devboard-ui-ux/scripts/preflight.sh .` → `applicable: true`.
- `design/tokens.json`, `openui.json`, and the Storybook config passed.
- `DESIGN.md` lint was unverified: no local `@google/design.md` install. Structure was checked; the
  lint command could not run. No design-system token or component artifact changed.

## Static and automated checks
| Command (from `.devboard`) | Result |
|---|---|
| `bun run check` | 0 errors, 0 warnings in 1,895 files. |
| `bun run test:client` | 968 pass, 0 fail, 4,663 assertions across 134 files. |
| `cargo test -p devboard --lib git_diff` | 8 pass, 0 fail; includes binary omission and empty commit. |
| `cargo test -p devboard --lib checkpoint` | 2 pass, 0 fail; legacy count and stored file list both parse. |
| `cargo test -p devboard --test flow_mode flow_goal_decisions_steering_and_conversation_round_trip` | 1 pass, 0 fail; the first checkpoint frame carries `src/app.txt` (`+version 1`, added) and `src/config.json`. |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0. |
| `bun run build` | exit 0; the embedded client and `crates/devboard/assets` were refreshed. |
| `cargo build -p devboard --bin devboard` | exit 0. |

`cargo fmt --check --all` reports pre-existing diffs in
`crates/devboard/src/goal_run.rs` (two `continue_generation_lane` call chains), a file this change
does not touch. The changed Rust files pass `rustfmt --check`.

## Browser evidence
- Server: the worktree's own debug binary, `serve --repo-dir .test-tmp/flow-visual/repo
  --state-dir .test-tmp/flow-visual/state --port 0` on `127.0.0.1:40819`.
- Data: a scratch Git repository under `.devboard/.test-tmp` with a base commit and three commits
  (a text feature, a fix, and a binary file). The server derived the checkpoints and commit diffs
  from Git; no snapshot was injected into the page. The live operator dashboard was not touched.
- Viewport: 1365×768 desktop, dark and light themes.

| Step | Observation | Evidence |
|---|---|---|
| Open commit `6a6d1c1` | Commit metadata, `Changed files 3 files`, one stack-level `Side by side` control, three file headers with status and +/- counts, unified syntax-highlighted diffs, hunk headers. | `commit-dark-1365.webp` |
| Click `Side by side` | All three diffs switched to split; one toggle remains; no unified diff remains. | `commit-side-by-side-1365.webp` |
| Open binary commit `3ff4569` | `.gitignore` renders a text diff; `logo.bin` keeps its header and shows `Content omitted: the file is binary.` with no diff body. | `commit-binary-omitted-1365.webp` |
| Switch to light theme | Diff background, hunk, addition, and readable text follow the theme tokens. | `commit-light-1365.webp` |
| 1024×720 viewport | Fresh throwaway server; commit `65a9707` renders two file headers and the stack control, no page-level horizontal overflow, diff stays inside the panel. | `commit-1024.webp` |
| Open a Changed files row | File diff tab still renders one header, one toggle, and one unified diff. | Observed; existing client test also covers it. |
| Open a decision | Decision detail still renders its selected file diff with one header and one toggle. | Observed; existing client test also covers it. |

## Gaps
- A mobile viewport was not captured; this console documents a 1024px desktop minimum and has no
  mobile surface. The 1024px rendering is the narrowest supported proof.
- `DESIGN.md` lint did not run because its local tool is not installed; no design-system artifact
  was modified by this change.
