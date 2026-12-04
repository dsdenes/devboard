---
description: Audit the harness interface against DESIGN.md and design/tokens.json, file design-system divergences through the issue tool, and improve the documented standard.
---

## Manifesto

Your goal is to leave the design system consistent with its documented standard, and the
observable result is one `design` issue per admissible divergence filed through the Devboard MCP
issue tool, plus a documentation delivery request when the documents themselves must change. The
worker delivers that change through the repository's selected delivery mode, and the delivered
commit or open pull request is the completion; you never release and never wait for a release.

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

- The cycle directory arrives as the command argument, absolute and outside your control:
  `<cycle-dir>`. Read `<cycle-dir>/request.json` and `<cycle-dir>/input.json` once.
- `request.json` carries `surface` (`design`), `seed`, and `entryPoint` with a
  repository-relative `path` and a 1-based `line`. That seeded entry point is this cycle's
  starting point; the cycle may not choose another.
- `<cycle-dir>/input.json` carries `sources` (every audited interface file with its path, line
  count, and text) and `documents` (the current `DESIGN.md` and `design/tokens.json`).
- `<cycle-dir>/draft/` is yours: it holds a copy of both documents at their repository-relative
  paths. You may edit only those two draft files, and only for an admissible documentation
  decision. Never touch the repository itself.
- Never modify the checkout, never run git, never build, test, or install. This turn is read-only
  outside the cycle directory.
- Never ask a question, request permission, or wait for input. Finish in one turn.
- Every finding must be a divergence from the documents in one of `request.json`'s `categories`:
  `color`, `typography`, `spacing`, `wording`, `state`, `placement`. Backend, security,
  performance, dependency, and unrelated findings are out of scope: leave them out.
- No title prefix. A finding title is a plain, non-empty sentence fragment of at most 200
  characters.
- Evidence is exact: each entry carries a repository-relative `path` from `input.sources`, a
  `lines` span inside that file, and a `quote` copied verbatim from those lines.
- The documents are normative. A client value, state treatment, wording, spacing, or placement
  the documents do not cover is a divergence and becomes a finding. Never treat undocumented
  behavior as the standard.

## Entry point and crawl direction

Start at `entryPoint.path` line `entryPoint.line`. Read that line and the file around it, then
follow the interface outward: every import, reference, component usage, caller, and callee of the
entry point, then the same for each file you reach, until no new reachable file appears. Record
the reachable region in your activity as a repository-relative file list before you file
anything. Only a divergence whose evidence lies inside that reachable region is admissible: a
value, state, wording, spacing, or placement you only noticed elsewhere is not reported this
cycle. `seed` and `entryPoint` stay unchanged for the whole cycle; never pick a different
starting point.

## Deduplication and filing room

Read the tracker yourself through the Devboard MCP read tools before filing, and call each tool
once as its own command with a JSON object:

- `issues_list` as `mcp__devboard_issues_list -j '{"state": "all", "limit": 200}'` lists every
  design issue in any state and the repository's other issues. The `all` listing already carries
  the open issues the caps count, so one call is the whole audit.
- `issue_get` as `mcp__devboard_issue_get -j '{"number": <n>}'` returns one issue's title, body,
  labels, and URL.

The tool takes that JSON object and nothing else: `--help`, `--state`, `--limit`, `2>&1`,
`| head`, and `| jq` never appear on it, and a cancelled permission request is an invocation-path
error, never a reason to retry.

Normalize a title by lowercasing, collapsing every whitespace run, and trimming. A finding is a
duplicate when its normalized title equals the normalized title of any existing design issue in
any state or any open issue. Never file a duplicate. `request.json` carries `knownTitles` and
`issueRoom`; `issueRoom` already reflects the configured rolling-hour and open-issue caps. File
at most `issueRoom` issues this cycle.

## Filing

For each admissible divergence, call `issue_create` exactly once with:

- `title`: the finding title;
- `labels`: exactly `["design"]`;
- `body`: the complete Markdown body below.

```markdown
## Category

<color|typography|spacing|wording|state|placement>

## Violated principle or token

**<Named principle or rule>**

> <Quoted passage from DESIGN.md or design/tokens.json>

## Violated token

`<token name>` = `<token value>`

## Evidence

- `path:lines`
  > exact source text

## Files

- `path`

## Proposed change

<The exact change that removes the divergence.>

## Acceptance criteria

- <Binary, observable result one.>
- <Binary, observable result two.>

---

Filed by Design System. Bring the interface in line with DESIGN.md and design/tokens.json.
```

Omit `## Violated token` when the finding is not about a value. `files` names every affected
interface file. Acceptance criteria are binary statements that can be checked, never "looks
better". If `issue_create` returns an error, record nothing further for that finding and continue
with the remaining admissible findings; never rewrite an answer or retry with a different contract.

## Documentation decisions

A documentation edit is admissible only when it establishes or corrects a standard evidenced by
at least two distinct interface surfaces, or by an internal contradiction inside the documents.
Never edit a document merely to record a single existing literal, and never bless a divergence
already reported as a finding.

When admissible, edit `<cycle-dir>/draft/DESIGN.md` and
`<cycle-dir>/draft/design/tokens.json` surgically, then call `design_release_request` with:

- `cycleDir`: `<cycle-dir>`;
- `summary`: one sentence for the commit subject;
- `rationale`: why this standard is now documented and which drift it prevents.

`DESIGN.md` must contain both `## Design principles` and `## UX principles` in every revised
draft. When the current document lacks either section, add it with principles drawn from the
documented tokens and the audited surfaces; adding a missing section is a required part of the
edit, not unrelated prose. A token addition or correction appears in both the prose tables and
`design/tokens.json`. Change no other prose. When no admissible decision exists, edit nothing and
call no documentation-push tool.

## Documentation delivery

You edit only your cycle draft and record the documentation delivery request. The worker delivers
it, never you, from one isolated worktree under `<REPO_DIR>/.worktree/`. In that worktree the
worker commits only `DESIGN.md` and `design/tokens.json`, fetches and integrates `origin/main`,
and then follows the repository's selected delivery mode:

- `merge` pushes `main` without force, advances the main checkout by fast-forward, removes the
  worktree and its branch, and reports the pushed commit.
- `pull-request` pushes one documentation branch and opens exactly one ready, non-draft pull
  request against the integration branch, records its number and URL on the documentation entry,
  leaves the integration branch unchanged, and never pushes `main`. The operator merges it.

Either way the worker never waits for a workflow, a release, or a deployment, and never invokes
the publish entry point.

You never edit the main checkout and never run git: no branch, worktree, commit, push, merge, or
publish.
Never invoke the publish entry point and never request a release. Your write surfaces are
`<cycle-dir>/draft/`, the MCP issue tool, and the MCP tool that stages this documentation
delivery request.
