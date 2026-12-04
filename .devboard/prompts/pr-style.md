---
description: Write the host's portable pr-style skill from its most recently merged pull requests.
---

# Pull request style profile

Produce one portable Agent Skill from merged pull request history, then stop. The skill is the only
deliverable: it records what a repository merges, so a future author or reviewer in it can size,
title, and describe a pull request from evidence instead of taste.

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

- **Empirical.** Every number, rule, and exemplar comes from merged pull requests of the target
  repository. Never invent a convention, a size target, or an example.
- **Portable skill.** The output is `<host>/.agents/skills/pr-style-profile/SKILL.md`, the directory
  that `npx skills add` and the skills.sh ecosystem discover. Its frontmatter carries exactly
  `name` and `description`, and `name` equals its directory name. This command is OMP- and
  Devboard-specific; the skill it writes is not.
- **Host only.** Everything this run writes stays inside the host checkout. Never edit repository
  code, draft a pull request, or change the harness.
- **Read-only forge.** Every forge request is a `GET`. Never comment, label, approve, merge, or
  push anything, and never print, log, or copy a credential.

## Inputs

`<host>` is the git top level of the current working directory: `git rev-parse --show-toplevel`. The
command arguments arrive as optional analyzer arguments:

- `--repo <path|url>` - a checkout path, a GitHub `owner/name`, or a forge URL such as
  `https://github.com/owner/repo`. Default: the current checkout.
- `--forge github|gitlab|gitea|bitbucket|azure` - for a self-hosted host whose name does not
  identify its forge.
- `--limit <n>` - sample a count other than 100.
- `--out <file>` - relocate the file; keep its parent directory named after the frontmatter `name`.

Arguments (empty means the current checkout): $ARGUMENTS

## Discover run

When the only argument is an existing directory under
`<host>/.omp/codebase/staging/`, this is the Discover PR Style agent. The run
produces the same analyzer bytes for publication instead of a standalone file:

1. Resolve `<devboard>` exactly as below.
2. Run `<devboard> pr-style --repo <host> --limit 100 --json` and read the JSON
   document it prints.
3. Call `discover_pr_style_stage` once with `stagingDir` set to the staging
   directory and `profile` set to `{"description": <document.description>,
   "body": <document.body>, "facts": <document.facts>}`. The tool writes
   `pr-style.json` and the managed `pr-style-profile` skill.
4. Never write `<host>/.agents/skills/**`, never stage a skill with
   `discover_skill_stage`, and never compute, round, or restate a statistic
   yourself. The analyzer's `facts` are the page's only numbers.
5. When the analyzer exits non-zero or prints no JSON, report its first error
   line and stage nothing. No profile is invented from an empty sample.
   When the document carries `facts.degraded: true`, report
   `facts.unavailable` as the reason the forge sample was unavailable: those
   facts describe git history only and the skill body says so.

## Run

Resolve `<devboard>` once from the `harnessDirectory` that `devboard_status` names:
`<harnessDirectory>/bin/devboard` when executable; otherwise the newer, by modification time, of
`<harnessDirectory>/target/release/devboard` and `<harnessDirectory>/target/debug/devboard`. If
neither exists, stop and report the missing harness binary.

Run from the host repository root:

```bash
<devboard> pr-style --repo <path-or-url> <flags>
```

The analyzer reads the 100 merged pull requests the forge returns newest first, classifies
automation pull requests, computes the size, complexity, title, branch, and description
statistics, and rewrites the skill file atomically. It prints `wrote` or `unchanged` plus the
output path and the sample size, and exits non-zero without writing when no merged pull request can
be read. It needs no runtime beyond the harness binary and `git`.

Defaults: a checkout target writes `<checkout>/.agents/skills/pr-style-profile/SKILL.md`; a URL or
`owner/name` target writes `./.agents/skills/pr-style-profile-<host>-<owner>-<repo>/SKILL.md` in the
current directory, with the same suffix in the frontmatter `name`.

## Forge access

GitHub uses the account this harness resolves for the target repository — the identity
`forge-auth check` reports, never whichever account is active — when `gh` is installed; an
explicit `GH_TOKEN` or `GITHUB_TOKEN` wins. Without a resolved account it reads the REST API with
`GH_TOKEN` or `GITHUB_TOKEN`. GitLab uses `glab`, else `GITLAB_TOKEN` or
`GITLAB_OAUTH_TOKEN`, else anonymous read. Gitea reads with `GITEA_TOKEN` or anonymously.
Bitbucket uses `BITBUCKET_ACCESS_TOKEN`, else `BITBUCKET_USERNAME` + `BITBUCKET_API_TOKEN`, else
anonymous read. Azure DevOps uses `AZURE_DEVOPS_EXT_PAT`, else `SYSTEM_ACCESSTOKEN`.

File paths come from GitHub only. On other forges the document omits area, hotspot, and test-path
statistics and says so; changed-file counts are still reported when the forge returns them.

## Degraded sample

When no forge credential can read the repository, the analyzer falls back to `git log` and writes a
file only when no forge-backed profile is already on disk. That file is explicitly marked degraded
in its frontmatter description and body: titles and branch names come from git history, bodies come
from commit messages where present, and authors, labels, and merge mechanics are unknown.

- Report the exact reason line the analyzer prints, and the credential that would fix it.
- Never describe the degraded file as a style or acceptance reference.
- A forge-backed profile already on disk is never overwritten by a degraded one; the analyzer exits
  non-zero and leaves the existing file untouched.
- When the analyzer exits non-zero, report the reason and write nothing.

## Using the produced skill

- Quote the size band as the middle half and the p90 as the practical ceiling; a larger change needs
  a split or a stated mechanical reason.
- Use the dominant title type and branch prefix exactly as reported.
- Match the description opener, heading order, and median length; copy the exemplars' register, not
  their content.
- Do not imitate automation pull requests, empty descriptions, or leftover template comments.
- Never claim approvals, review rounds, CI duration, or merge method: the sample does not measure
  them.

## Verify before reporting

1. Read the produced file and confirm its frontmatter has exactly `name` and `description`, the
   `name` matches its directory, and the description names the repository.
2. Confirm `## Sample` states the forge, source identity, selection query, sample and primary
   counts, and the automation count.
3. Confirm `## Exemplars` quotes verbatim merged descriptions, and that every statistic names its
   sample.
4. Confirm no absolute machine path, token, or URL with user info appears in the file, and that the
   provenance line names the `/discover-pr-style` command.
5. Run the same command again and confirm it prints `unchanged`.

Report the output path, the sample size, the merge window, the automation count, and the
verification you ran.
