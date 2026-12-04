---
description: Collect durable implementation knowledge from human pull request comments and write it as the host's portable pr-comment-knowledge skill.
---

# Collect pull request knowledge

Produce one portable Agent Skill from human review comments, then stop. The skill is the only
deliverable; it records what a future implementer in this repository cannot recover from the code.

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

- **Comments only.** Never use pull request descriptions, diffs, commit messages, code, or linked
  issues as sources.
- **Human comments only.** Automated review agents, bots, CI reports, and service accounts are
  excluded. Never reintroduce their claims.
- **Facts only.** One bullet per fact, stating what is true. A disputed or unconfirmed claim goes
  under `Open`; it is never presented as settled.
- **Durable.** Keep rules, constraints, edge cases, data contracts, and decisions that outlive the
  pull request. Drop approvals, thanks, status chatter, and restatements.
- **Append and deduplicate.** Re-runs add only pull requests missing from the state file. A newer
  comment that proves a fact wrong replaces or deletes the stale bullet; unresolved disagreement
  goes under `Open`. Never leave two contradictory bullets.
- **Portable skill.** The output is `<host>/.agents/skills/pr-comment-knowledge/SKILL.md`, the
  directory that `npx skills add` and the skills.sh ecosystem discover. Its frontmatter carries
  exactly `name` and `description`, and `name` equals its directory name. This command is
  OMP-specific; the skill it writes is not.
- **Host only.** Everything this run writes stays inside the host checkout: the skill, the raw
  collection, and the state file. Never write into `.devboard/` source files or the harness.

## Inputs

The command arguments arrive as at most two whitespace-delimited tokens:

1. `count|all` - optional. A positive integer selects that many most recently created pull
   requests. `all` selects every pull request. Default: `100`.
2. `owner/repo` - optional. Default: the GitHub remote of the current checkout.

Reject anything else, for example a non-numeric count or a third token, and print the expected
usage. Do not reinterpret an invalid argument as a different selection.

## Discover runs

When the first argument is an existing directory under
`<host>/.omp/codebase/staging/`, this is the Discover PR Comment Knowledge
agent. Its arguments are `<staging-dir> <count>`:

- `count` is `0` (all history) or a positive integer (the newest N), default
  `100`. The page validates it before start and names any refusal.
- The published state is `<host>/.omp/codebase/pr-comment-knowledge.json`; the
  skill is `<host>/.omp/skills/pr-comment-knowledge/SKILL.md`, rendered by
  publication from the staged facts. A Discover run never writes
  `<host>/.agents/skills/**`, never calls `discover_skill_stage`, and never
  touches the standalone processed-state file.
- Read the existing published document before extracting. Its `processed`
  numbers are the pull requests already reviewed; process only collected
  pull requests that are missing from that set. A rerun whose selected window
  holds nothing new stages nothing new.
- Produce the complete resulting facts, not a delta. Keep every prior fact the
  new comments do not contradict, narrow one they sharpen, replace or remove
  one they prove wrong, and move unresolved disagreement to `open`. The same
  human-comments-only rule applies: descriptions, diffs, commits, bots, CI,
  and linked issues are not sources.
- Collect into `<host>/.omp/codebase/pr-comment-knowledge-raw/` with
  `bash .omp/commands/discover-pr-knowledge.sh <count|all> <owner/repo> <dir>`.
- Stage exactly one document with `discover_pr_knowledge_stage`:

```json
{
  "schemaVersion": 1,
  "requestedCount": 100,
  "pullRequests": [
    {"number": 42, "title": "fix(orders): keep the empty total at zero", "mergedAt": "2026-05-04T10:00:00Z"}
  ],
  "rules": ["Treat an empty order total as zero, never as a missing value."],
  "pitfalls": ["A missing total is not the same as a zero total."],
  "open": []
}
```

  `pullRequests` is the collected window, newest first and unique, and must
  list at least one pull request. `0` reads all; a positive count reads only
  the newest N. Every bullet is one durable fact, without its own bullet
  marker, URL, or date.
- When no authenticated `gh` account can read the repository, no pull request
  exists, or no comment yields a durable fact, report the concrete reason and
  stage nothing. The page then shows the failure instead of an invented rule.

## What to keep

Include: business and domain rules; why a boundary, flag, or flow exists; failure modes, nulls,
empty collections, concurrency, retries; field paths, key composition, invalidation; vendor quirks
and error mapping; test coverage contracts and flaky-environment facts; rollout, flag, logging, and
redaction constraints.

Exclude: approvals, thanks, emoji, chatter; CI, coverage, and bot findings; restatements of the
diff; mechanical requests with no rule behind them; unanswered questions and speculation; secrets,
tokens, personal data, passenger or booking identifiers; payloads, logs, and diff hunks; anything
found only in a description, diff, commit, linked issue, or code.

Threads: an inline review thread is one unit. The reviewer states a claim; the author's reply
settles it. A reply that only says "fixed" is insufficient unless the surrounding text carries the
reason. Unresolved disagreement or an unanswered concern becomes one `Open` bullet naming the
question.

Quality bar: specific (name the field, path, flag, or condition), reusable (changes how a future
implementer builds, tests, or operates), and short - one line, ideally under 200 characters. Reuse
the comments' vocabulary; do not rename domain terms.

## Procedure

### 1. Preflight

Run from the host repository root (`git rev-parse --show-toplevel`). Confirm `gh` and `jq` exist.
The collector resolves an authorized `gh` account by itself; if no authenticated account can read
the repository, report that and stop.

Create the state file `.devboard/.tmp/pr-comment-knowledge/processed.json` if missing:

```json
{
  "repositories": {}
}
```

Create the skill file if missing, with this shape and no facts yet:

```markdown
---
name: pr-comment-knowledge
description: 'Read before implementing or reviewing a change in <owner/repo>: durable rules and pitfalls learned from human pull request comments there.'
---

# Pull request knowledge — <owner/repo>

Rules and pitfalls from human pull request comments only (PRs #<min>–#<max>); no descriptions, diffs, commits, or bots. Generated by the `discover-pr-knowledge` command; do not hand-edit.

## Rules

## Pitfalls
```

The `description` is one quoted line naming the repository and when to read the skill; the
`PRs #<min>–#<max>` line records the reviewed range.

### 2. Collect comments

```bash
bash .omp/commands/discover-pr-knowledge.sh <count|all> <owner/repo> \
  .devboard/.tmp/pr-comment-knowledge/raw
```

The script writes `prs.jsonl`, `index.jsonl`, `pr-<number>.md`, `comments.jsonl`, and
`manifest.json` under that directory. Use `FORCE=1` only when the user asks to refresh
already-collected pull requests; otherwise let it skip.

### 3. Select new pull requests

Read the processed numbers for this repository:

```bash
jq -r --arg repo '<owner/repo>' '.repositories[$repo].pullRequests[]?' \
  .devboard/.tmp/pr-comment-knowledge/processed.json | sort -n
```

Process collected pull requests not in that set, oldest first (ascending number). If every
collected pull request is already processed, report the no-op and stop. Work in batches of at most
10; after each batch write the facts and update the state file before starting the next batch.

### 4. Extract knowledge

Read `pr-<number>.md` completely. For each comment decide whether it carries a fact a future
implementer needs, applying What to keep above. Search the skill body for the same fact before
adding a bullet:

- same fact, new comment: skip;
- new comment narrows an existing fact: edit that bullet to the narrower rule;
- new comment proves an existing fact wrong: replace the stale bullet (delete it when nothing
  remains true) - do not keep both;
- genuinely new: append one bullet.

### 5. Write the skill

- `Rules` holds settled facts and constraints; `Pitfalls` holds failure modes and traps. Create a
  section only when it has a bullet; add `Open` only for an unresolved claim or disagreement.
- No `###` subheadings, no bold labels, no evidence links, no authors, no dates, no counts, no
  processed-pull-request table. One fact per bullet, ending with `.`.
- Update the `PRs #<min>–#<max>` line to cover every processed pull request.
- Never add a placeholder section, an empty bullet, or a TODO.

### 6. Verify

```bash
skill=.agents/skills/pr-comment-knowledge/SKILL.md
grep -nE 'https?://|@[A-Za-z0-9_]|20[0-9]{2}-[0-9]{2}-[0-9]{2}' "$skill"  # nothing
grep -nE '^### |^\*\*' "$skill"                                            # nothing
grep -nE 'gho_|ghp_|github_pat_|AKIA|BEGIN PRIVATE KEY' "$skill"           # nothing
grep -E '^- ' "$skill" | sort | uniq -d                                    # nothing
grep '^## ' "$skill"          # only ## Rules, ## Pitfalls, ## Open
head -3 "$skill"              # --- / name: pr-comment-knowledge / description: ...
jq -e . .devboard/.tmp/pr-comment-knowledge/processed.json >/dev/null
```

- Every pull request number added to the state file must exist in `index.jsonl`, and the run's new
  list must equal the difference between the collected set and the previous state.
- Re-check the new text for passenger or booking identifiers; redact anything found.
- Report exact counts and the skill path. Never claim a verification you did not run.

## Re-runs and refreshes

- A normal re-run collects the newest `count` pull requests, skips those in the state file, and
  appends facts from the new ones.
- To refresh already-processed pull requests, remove their numbers from the state file, run the
  collector with `FORCE=1`, re-read only the changed `pr-<number>.md` files, correct bullets in
  place, then add the numbers back. A refresh happens only when the user asks for it.
- The raw collection and the skill are both derived; the state file is the authority for what has
  been reviewed, so never trim it without re-reading the pull requests it named.

## Stop and report when

- No authenticated `gh` account can read the repository.
- The repository has no pull requests.
- Every collected pull request is already in the state file (no-op).

## Output structure

1. Selection: repository, count or `all`, pull-request range
2. Collection: pull requests collected, human comments found
3. Extraction: new pull requests processed, facts added, facts corrected or merged
4. Skill: path, bullet count, sections present
5. Verification: commands run and their results
6. Residual notes: unresolved claims kept under `Open`
