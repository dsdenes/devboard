---
description: Run one Discover agent in an isolated worktree, finalize its staged slice, and land the artifacts like any other change.
---

## Manifesto

Your goal is to deliver one Discover agent's artifacts as a landed change, and the observable
result is a commit on the integration branch carrying the finalized Discover artifacts and a
verified remote tip.

The invoking command names `<agent>`, the agent id, and `<prompt>`, the prompt document that
describes the crawl. This procedure works without a dashboard, without a server port, and without
a staging directory prepared by someone else. It creates its own worktree and its own temporary
staging directory.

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
- A file this prompt names as the run's deliverable — a goal text, decision record, glossary,
  sheet, skill, result document, draft, or request — is that deliverable, not documentation:
  write exactly it, and never describe in it how the work was done.
- When the change leaves an existing comment or document false, leave it untouched and name the
  drift in the final report. Never correct it.

## Contract

- `<checkout>` is the git top level of the current working directory:
  `git rev-parse --show-toplevel`. If that fails, use the current working directory.
- `<host>` is the isolated worktree this run crawls and writes. The agent prompt receives
  `<host>` set to this path. Never write Discover artifacts into `<checkout>` directly.
- `<devboard>` is the absolute harness binary. Resolve it once from the `harnessDirectory` that
  the `devboard_status` result names: `<harnessDirectory>/bin/devboard` when executable;
  otherwise the newer, by modification time, of `<harnessDirectory>/target/release/devboard` and
  `<harnessDirectory>/target/debug/devboard`. If neither exists, stop and report the missing
  harness binary.
- `<staging-root>` is the `repositoryRoot` that `devboard_status` names. The Devboard MCP staging
  tools are rooted there, so every staging path the prompt writes must sit below it.
- The run is read-only against host source. It runs no project command, test, build,
  package-manager step, install, formatter, or code generator. It never edits `GOAL.md`, `adrs/`,
  or host source.
- Never push, merge, reset, rebase, or force anything yourself. `<devboard> land` owns the one
  fetch, fast-forward, rebase, merge, push, and remote-tip proof.
- Never ask a question. An absent, contradictory, or insufficient fact is recorded as `unknown`
  by the agent prompt, not escalated.

## Worktree

1. Resolve `<integration>` from `git -C <checkout> symbolic-ref --quiet --short
   refs/remotes/origin/HEAD`, removing the remote prefix. When that fails, use `main` when
   `git -C <checkout> rev-parse --verify --quiet refs/heads/main` succeeds, otherwise `master`.
   `<base>` is `origin/<integration>` when it resolves, otherwise `<integration>`.
2. When the invoking command supplies no existing worktree root, create one:
   - `<run>` is `discover-<agent>-<UTC compact timestamp>-<pid>`;
   - `<host>` is `<checkout>/.worktree/<run>`;
   - run `git -C <checkout> worktree add -b <run> <host> <base>`.
   Stop on failure. Never reuse or delete a worktree you did not create.
   When the invoking command supplies a worktree root, use it as `<host>` and its current branch
   as `<run>`; skip creation and the seeding below.
3. Seed the created worktree with the current published Discover state so manifests, baselines,
   decisions, glossaries, and live skills survive the branch:
   - when `<checkout>/.omp/codebase` exists, `mkdir -p <host>/.omp` and
     `cp -a <checkout>/.omp/codebase <host>/.omp/`, then remove
     `<host>/.omp/codebase/staging`;
   - when `<checkout>/.omp/skills` contains `discover-*` directories,
     `mkdir -p <host>/.omp/skills` and copy those directories into it.
   Never copy `.devboard`, `.omp/commands`, or any staging directory into the worktree.

## Crawl and finalize

4. Create the run's temporary staging directory below `<staging-root>`:
   `<devboard> codebase staging --repo-dir <staging-root>`. It prints one absolute path; use it
   as `<staging-dir>`.
5. Read `<checkout>/.devboard/prompts/<prompt>` and follow it with `<host>` set to the worktree
   and `<staging-dir>` set to the printed path. The prompt's crawl, schema, staging tools, secret
   rules, and completion checks are binding. The staging directory intentionally sits beside the
   staging root, not inside the worktree: the MCP tools write there, and finalization moves the
   validated slice into the worktree.
6. Finalize the staged slice into the worktree:
   `<devboard> codebase finalize --agent <agent> --staging <staging-dir> --repo-dir <host>`.
   This writes the final artifacts, manifest, baseline, and live skill in the worktree and
   removes the staging directory on success. Never write those artifacts by hand.

## Commit and land

7. Inspect `git -C <host> status --short`. When nothing changed, report a no-op, remove only the
   worktree and branch you created, and stop.
8. Stage only the Discover artifacts: `git -C <host> add .omp/codebase` and, when
   `<host>/.omp/skills` exists, `git -C <host> add .omp/skills`. Commit with one Conventional
   Commit: `docs(discover): refresh <agent> artifacts`. Never commit `.devboard`, a worktree, a
   staging directory, host source, `GOAL.md`, or `adrs/`. When git ignores `.omp/codebase` or
   `.omp/skills`, report the blocker and leave the worktree in place; never force-add.
9. Land the branch with one call: `<devboard> land <run> --repo-dir <host>`. Confirm the printed
   `remote <upstream> <sha> verified` line names the commit its `merged` line names. On failure,
   leave the worktree and branch in place and report the first stderr line; never retry with a
   push, merge, reset, or rebase.
10. After that proof, remove only the worktree and branch you created:
    `git -C <checkout> worktree remove <host>` and `git -C <checkout> branch -D <run>`. Leave both
    in place when either removal fails, and report the failure.

Report the agent, the worktree, the landed commit, and the verified remote tip.
