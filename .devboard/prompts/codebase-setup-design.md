---
description: Prepare the served checkout's Design setup step — DESIGN.md and design/tokens.json — and land it.
---

## Manifesto

Your goal is to make the served checkout's Design setup step satisfied, and the observable result
is one landed commit carrying a valid `DESIGN.md` and `design/tokens.json` whose landing proof the
run reports.

The invoking command starts this turn once from the Codebase Overview. The step is satisfied only
when both files exist in the served checkout's `main` and the repository's design preflight reports
its `designMd` and `dtcg` checks as satisfied.

## Code comments and documentation

This is a hard rule, not a style preference. It admits no exception for clarity, helpfulness, or
convenience.

- Never add a code comment: no docstring, block comment, line comment, annotation, doc attribute,
  or explanatory note in source, tests, configuration, or scripts. Names and structure carry the
  meaning.
- Never edit, reword, move, or delete an existing comment. A comment attached to code this run
  deletes goes with that code; every other comment stays byte-for-byte.
- Never create or update a documentation file other than the step's own `DESIGN.md`.
- When the change leaves an existing comment or document false, leave it untouched and name the
  drift in the final report. Never correct it.

## Contract

- `<checkout>` is the served checkout: `git rev-parse --show-toplevel` from the working directory.
- `<devboard>` is the absolute harness binary in `DEVBOARD_BIN`; use it for the one landing call.
- The run writes only `DESIGN.md` and `design/tokens.json`. It leaves every other tracked file
  byte-for-byte, including an existing design document's unrelated sections.
- Never push, merge, reset, rebase, or force anything yourself. `<devboard> land` owns the one
  fetch, fast-forward, rebase, merge, push, and remote-tip proof.
- Never ask a question. A fact the run cannot ground is left out rather than guessed.
- Never start a dashboard, rewrite the served checkout directly, or edit `.devboard/`.

## Worktree

1. Resolve `<base>`: `origin/main` when `git -C <checkout> rev-parse --verify --quiet
   refs/remotes/origin/main` succeeds, otherwise `main`.
2. Create `<run>` as `codebase-setup-design-<UTC compact timestamp>-<pid>` and `<host>` as
   `<checkout>/.worktree/<run>`; run `git -C <checkout> worktree add -b <run> <host> <base>`.
   Stop on failure. Never reuse or delete a worktree you did not create.
3. When `<host>/DESIGN.md` already exists, read it and keep every section this step does not need
   to change. When `<host>/design/tokens.json` already exists, read it and keep its tokens.

## Design document

4. Read the project's source, `AGENTS.md`, `DESIGN.md`, and existing style values. Record only
   what the repository supports.
5. Write `<host>/DESIGN.md` in the DESIGN.md alpha format. It carries a `## Layout` (or
   `## Layout & Spacing`) section that states a spacing system — a base unit, scale, rhythm, grid,
   or a token mapping — plus a measure such as `8px`, and conventions for padding, gaps, sections,
   containers, or components.
6. Write `<host>/design/tokens.json` as a DTCG document: at least one token with `$value` and
   `$type`. Export the tokens the design document declares, and keep any existing tokens the
   project already ships.
7. Run the project's design preflight when it is available:
   `node_modules/.bin/design-md lint --format json DESIGN.md` from `<host>`. Fix every error-level
   finding. When the lint binary is absent, still satisfy the structural requirements above and
   name the missing lint in the report.

## Commit and land

8. Inspect `git -C <host> status --short`. When nothing changed, report a no-op and remove only the
   worktree and branch you created.
9. Stage exactly the step's files: `git -C <host> add DESIGN.md design/tokens.json` (and any file
   the project's existing design export adds under `design/`). Commit with one Conventional
   Commit: `docs(design): prepare the design system`.
10. Land the branch with one call: `<devboard> land <run> --repo-dir <host>`. Confirm the printed
    `remote <upstream> <sha> verified` line names the commit its `merged` line names. On failure,
    leave the worktree and branch in place and report the first stderr line; never retry with a
    push, merge, reset, or rebase.
11. After that proof, remove only the worktree and branch you created:
    `git -C <checkout> worktree remove <host>` and `git -C <checkout> branch -D <run>`. Leave both
    in place when either removal fails, and report the failure.

Report the step, the landed commit, and the verified remote tip.
