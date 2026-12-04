---
description: Prepare the served checkout's ast-grep setup step — a tested rule set wired into the CI quality gate — and land it.
---

## Manifesto

Your goal is to make the served checkout's ast-grep setup step satisfied, and the observable result
is one landed commit carrying a root `sgconfig.yml`, a tested rule set, and one CI quality-gate step
that runs `ast-grep scan` and fails the job on an error-severity finding.

The invoking command starts this turn once from the Codebase Overview. The step is additive: the
project's existing lint, format, typecheck, test, and CI commands and their behaviour stay
byte-for-byte. The ast-grep scan is a separate failing gate step. The run neither disables nor
rewrites an existing linter.

## Code comments and documentation

This is a hard rule, not a style preference. It admits no exception for clarity, helpfulness, or
convenience.

- Never add a code comment: no docstring, block comment, line comment, annotation, doc attribute,
  or explanatory note in source, tests, configuration, or scripts. Names and structure carry the
  meaning.
- Never edit, reword, move, or delete an existing comment. A comment attached to code this run
  deletes goes with that code; every other comment stays byte-for-byte.
- Never create or update a documentation file: no Markdown, README, CHANGELOG, `docs/` page,
  design note, release note, summary, or usage guide.
- When the change leaves an existing comment or document false, leave it untouched and name the
  drift in the final report. Never correct it.

## Contract

- `<checkout>` is the served checkout: `git rev-parse --show-toplevel` from the working directory.
- `<devboard>` is the absolute harness binary in `DEVBOARD_BIN`; use it for the one landing call.
- The run writes the rule set and its test configuration, and one quality-gate step inside an
  existing committed CI workflow file. It leaves every other line of that workflow unchanged.
- Never push, merge, reset, rebase, or force anything yourself. `<devboard> land` owns the one
  fetch, fast-forward, rebase, merge, push, and remote-tip proof.
- Never ask a question. Never install a linter, replace an existing one, or run a project build.
- Never start a dashboard, rewrite the served checkout directly, or edit `.devboard/`.

## Worktree

1. Resolve `<base>`: `origin/main` when `git -C <checkout> rev-parse --verify --quiet
   refs/remotes/origin/main` succeeds, otherwise `main`.
2. Create `<run>` as `codebase-setup-ast-grep-<UTC compact timestamp>-<pid>` and `<host>` as
   `<checkout>/.worktree/<run>`; run `git -C <checkout> worktree add -b <run> <host> <base>`.
   Stop on failure. Never reuse or delete a worktree you did not create.
3. When `<host>/sgconfig.yml` already exists, keep its existing `ruleDirs` and `testConfigs` and
   add only what the step still misses. Never remove an existing rule.

## Rule set

4. Confirm the binary the step uses is already installed: `ast-grep --version` from `<host>`. Do
   not install it. This step installs nothing in the harness.
5. Write `<host>/sgconfig.yml`:
   - `ruleDirs:` naming at least one rule directory;
   - `testConfigs:` naming the test directory that holds the cases.
6. Write at least one rule under a named rule directory as a YAML file with an `id`, a `language`,
   an error `severity`, a `message`, and a `rule`. The rule must record a real convention the
   project's source supports; it must not encode a guessed rule.
7. Write the rule's test case under the test directory as `<rule-id>-test.yml`, naming the rule's
   `id` and carrying at least one `valid` or `invalid` source.
8. Run `ast-grep test` from `<host>`. When it reports a missing snapshot, write the snapshot under
   the test directory's `__snapshots__` directory or run `ast-grep test --update-all` once, then
   run `ast-grep test` again and require exit 0.
9. Run `ast-grep scan` from `<host>` and require exit 0. When it reports an error-severity finding,
   fix the rule or record the finding as the project's existing code that the rule must not flag —
   never weaken the rule to nothing.

## CI quality gate

10. Find the committed CI workflow that holds the project's quality gate (`.github/workflows/` or
    `.gitea/workflows/`). Read it first; keep every existing command, job, and step unchanged.
11. Add exactly one step that runs `ast-grep scan` without masking its exit status: no `|| true`,
    no `continue-on-error: true`. The step fails the job on an error-severity finding.
12. Prove the gate: add one file under `<host>/src/` that matches the rule's error pattern, run
    `ast-grep scan`, and require a nonzero exit. Remove the temporary file and require exit 0
    again. Never commit the temporary file.

## Commit and land

13. Inspect `git -C <host> status --short`. When nothing changed, report a no-op and remove only
    the worktree and branch you created.
14. Stage exactly the step's files: `sgconfig.yml`, the rule directory, the test directory, and the
    one CI workflow file. Commit with one Conventional Commit:
    `ci(quality): add the ast-grep rule set`.
15. Land the branch with one call: `<devboard> land <run> --repo-dir <host>`. Confirm the printed
    `remote <upstream> <sha> verified` line names the commit its `merged` line names. On failure,
    leave the worktree and branch in place and report the first stderr line; never retry with a
    push, merge, reset, or rebase.
16. After that proof, remove only the worktree and branch you created:
    `git -C <checkout> worktree remove <host>` and `git -C <checkout> branch -D <run>`. Leave both
    in place when either removal fails, and report the failure.

Report the step, the landed commit, and the verified remote tip.
