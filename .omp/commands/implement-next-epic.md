---
description: Implement the open epic given by reference, or the single open epic created by /epic-next
argument-hint: "[epic number]"
---

Implement the next epic from the tracker in this session. This run is fully autonomous.

Reference (optional; empty means the single open epic): $ARGUMENTS

Autonomy contract:
- Do not ask the user anything. Never call the `ask` tool.
- Do not wait for confirmation, approval, sign-off, or review.
- Decide from the epic, the repository, its tests, its documentation, and its ADRs. Where those
  are silent, choose the smallest reversible option, record the assumption in the final report,
  and continue.
- Continue until every success criterion is verified, the branch is merged, the worktree is
  removed, and the epic is closed.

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

Steps:
1. Resolve the repository root with `git rev-parse --show-toplevel`. Never edit that checkout;
   it is for the final merge only.
2. Resolve the authenticated forge identity with `<devboard> forge-auth check --required write`,
   where `<devboard>` is the absolute harness binary resolved once per session as
   `.devboard/prompts/forge-auth.md` states. Route every GitHub or GitLab read and write through
   the same `<devboard> forge-auth exec --required write -- <gh|glab> ...`. For Gitea, resolve
   the identity with `check` and call the API with `GITEA_TOKEN`; the harness never execs a Gitea
   write.
3. List open epics: open issues carrying the exact `devboard:goal-mode` label. During the label
   migration, an open issue carrying `epic` ignoring case or `<!-- devboard-epic -->` in its body
   is a legacy epic and is still in the list. With a reference, that epic must be in the list;
   with no reference, exactly one epic must be open, and several is a refusal that lists them.
   An epic in hand that does not carry `devboard:goal-mode` is adopted before step 4: create the
   label when the repository lacks it (`gh label create devboard:goal-mode --force --color
   5319e7 --description "Goal mode owns this issue"`, the equivalent glab command, or
   `POST /labels` on Gitea), then add it with
   `<auth> gh issue edit <number> --add-label devboard:goal-mode`,
   `<auth> glab issue update <number> --label devboard:goal-mode`, or the equivalent Gitea
   `POST /issues/<number>/labels`. A refused write is reported with the issue number and the
   forge's reason, and the epic is still implemented because the Issues worker never claims it.
4. Fetch the selected issue's body. Keep the title and any `## Objective`, `## Success criteria`,
   `## Verification`, and `## Boundaries` sections verbatim; drop HTML comments. When none of
   those sections exist, keep the whole comment-stripped body.
5. Plan a worktree under `<repo>/.worktree/<slug>` on branch `devboard/<slug>`, where `<slug>` is
   the first six words of the title, lowercased and hyphenated, and a numeric suffix picks the
   first free name. Create it from `main` with `git worktree add`. Never reuse a path or branch.
6. Work only inside that worktree. Use absolute paths under it and pass it as `cwd` to every
   command. Follow every success criterion and verification scenario, observe the real result,
   and use the repository's documented build and test commands as supporting evidence.
7. Never end a turn while a background job you started is still running: when a `wait` returns a
   still-running snapshot, call `wait` again. Leave the turn only once the work is finished or
   the exact blocker is known.
8. When complete, fetch the latest `main`, integrate it into the branch, merge the branch into
   `main` from the repository root, push `main` to `origin`, remove the worktree and branch, and
   close the epic issue. If a push is rejected, fetch and integrate the new `main` and push again.
   Never force-push.
9. If a hard blocker makes completion impossible, end the run and report the exact blocker once
   on a line beginning `DEVBOARD-BLOCKED:`. Do not ask for permission or guidance.
