# Discover skill header — UX brief

## Identity

- Route: `/`, Discover mode, skill page (`data-tab` = `testing-strategy`, `naming-conventions`,
  `coding-conventions`, `architecture-boundaries`, or `glossary`).
- Title: the page header names the selected skill; the panel header names its file,
  `<skill>/SKILL.md`.
- Auth/role: local developer or operator. No account or role model exists in the interface.
- Entry points: Discover sidebar skill rows, the command palette (`discover.tab.<slug>`), or a
  restored layout whose active Discover tab is a skill.

## Goal

- Primary goal: read one generated policy skill and tell, in one glance, which file is open and
  what condition it is in.
- Success signal: the header states the file and one state word, and the body renders the skill
  file's text read-only, so the reader never mistakes the panel for an editor.
- Secondary goals: read the generated baseline while the live skill file is missing outside the
  interface, and read the pending notice before a Discover run has generated the file.

## Arrival context

- What the user knows: the skill page shows one generated policy skill; the sidebar already
  marks a skill as edited or missing.
- What they carry in: a generated skill, an edited skill, a skill whose live file is gone, or a
  skill no Discover run has generated yet.
- Prior page/state: another Discover page, another skill, or another mode.
- Device/network assumptions: desktop, at least 1024×720, local WebSocket; no mobile layout.
- Urgency: low. The panel is read, not operated.

## Relationship to other pages

- Upstream: a Discover run publishes the generated baseline and the live skill.
- Downstream: implementation agents in the host load the live skill from `.omp/skills/`.
- Loops: open a skill → read its state and text → leave, or start the agent above to generate a
  missing or never-generated file.
- State left behind: none. The page writes nothing.

## Journeys

### Journey 1 — verify the open file

- Trigger: the developer opens a generated skill to read it.
- Steps: read the page title, then the relative path, the state word, and the body.
- Decision points: whether this is the policy that owns the rule; whether the file on disk
  differs from the generated baseline.
- Success: the path, the state word, and the file's text are readable in one glance.
- Failure routes: a deleted live file is stated as `Live file missing`, not as a clean skill.
- Recovery: regenerate the skill by starting the Discover agent above.
- Exit: leave the page, or select another skill from the sidebar.

### Journey 2 — read a skill no run has generated

- Trigger: the skill page is opened before any Discover run published that file.
- Steps: read `Not generated yet` in the header and the pending notice in the body.
- Decision points: whether to start the Discover agent now.
- Success: the notice names the Start control above and the panel still renders its header.
- Failure routes: none; the state is normal for an unpublished file.
- Recovery: start the agent above; the page fills from the next snapshot.
- Exit: the generated file, or another skill.

### Journey 3 — read a skill whose live file was removed

- Trigger: the live skill file was deleted outside the interface.
- Steps: open the skill, read `Live file missing`, read the generated baseline in the body.
- Decision points: whether to regenerate the file now or leave it absent.
- Success: the error state is visible and the body still shows the generated baseline, so the
  policy stays readable.
- Failure routes: none; the fallback text is the generated baseline of the same file.
- Recovery: start the Discover agent above to recreate the live file.
- Exit: the clean header, or another skill.

## Non-goals

- Editing, saving, or reverting a skill from this page: the product removed the skill editor and
  the panel is read-only.
- A rendered Markdown preview or split pane.
- Editing the generated baseline in place.
- A page-level state badge or purpose line; the sidebar already owns the edited/missing flag.
- Mobile behavior below 1024×720.

## Assumptions

- The five skill names are fixed by the Discover contract.
- The page title is distinct from the file path and stays above the skill panel.
- Every state word the header renders comes from `discover.skillState(activeSkill)`, and the body
  text from `discover.skillText(activeSkill)`.
