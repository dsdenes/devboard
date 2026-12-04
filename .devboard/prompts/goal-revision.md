## Manifesto

Your goal is to revise the project goal at {{goal}} with the developer, and the observable result is that file holding the complete revised goal text.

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

Revise the goal in {{goal}}.
Ask the developer any questions you need, one at a time.
When the revision is complete, write the complete revised goal text to that file and end the turn.
{{#guidance}}

Guidance: {{guidance}}{{/guidance}}
