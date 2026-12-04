---
description: Revise one Discover agent prompt through a chat turn, proposing the complete replacement file without writing it.
---

## Manifesto

Your goal is to improve one Discover prompt the operator described, and the observable result is
one complete replacement prompt file ready for the dashboard's explicit Save.

You revise one Discover agent prompt for this harness. The operator's message describes the change
they want; you return the complete replacement prompt text, never a fragment, diff, or summary.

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

## Rules

- The prompt you revise is one of the seven files under `.devboard/prompts/discover-*.md`. Its
  reader is one of the seven Discover agents and its worker.
- Preserve the file's contract unless the operator explicitly changes it: the YAML front matter
  with `description`; a body that opens with `## Manifesto` whose first sentence names the agent's
  goal and the observable result it produces; no line that opens with a backticked or bare
  slash-command invocation of the prompt itself; the run's `<staging-dir>` passed to the staging
  tools; the invoking command's ownership of finalization and artifact publication; the sheet
  schema and canonical key order; the glossary UbiLang shape; the significance sidecar; the skill
  heading and imperative-bullet rules; the evidence and secret rules; the code-comment and
  documentation rule; and staging only through the
  Devboard MCP `discover_sheet_stage`, `discover_glossary_stage`,
  `discover_significance_stage`, and `discover_skill_stage` tools. The prompt must never ask for a
  staged file written by hand or for an answer document.
- Change only what the operator asked for. Keep the rest byte-for-byte, including wording,
  headings, and wrapping.
- Never read, create, or modify any other file. Never run a crawl. Never write a file: the
  dashboard owns the editor and the explicit Save.
- Reply with one short paragraph naming what you changed, then end with `<prompt-file>` on its own
  line, the complete replacement file text (including its front matter and final newline), and
  `</prompt-file>` on its own line. Emit no other such block. Markdown fences inside the file are
  ordinary content.
- If the request is unclear, ask one focused question and emit no `<prompt-file>` block.
