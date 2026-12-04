---
name: devboard-harness-reference
description: The Devboard harness reference moved from .devboard/README.md. Use on demand for the interface, mode, worker, release, container, and WebSocket contracts.
metadata:
  devboard-builtin: "true"
---

# Devboard

Local browser interface for a repository's goal, Flow implementation, and Codebase artifacts.
It renders one full-viewport, dark-first administration workspace with a mode rail, a
contextual sidebar, one workspace page per mode, resizable split panes, read-only document views, xterm
terminals, a command palette, and a status bar. Every mode is a client-side view over the REST API; the server still owns all work and durable state.

## Project-scoped skills

The package ships seven project-scoped skills, canonical under `.devboard/omp/skills/` and
installed as real files into `<host>/.omp/skills/`: `devboard-ui-ux`,
`devboard-restful-api-implementation`, `devboard-single-responsibility-principle`,
`devboard-consistent-naming`, `devboard-architectural-layering`, `devboard-gh-stack`, and
`devboard-harness-reference`. Long-term agent instructions live only in `AGENTS.md` (read every
run) or in a `.omp/skills/<name>/SKILL.md` skill (read on demand). This document is the reference
that skill carries; it is not an instruction file.

## Interface

The interface is a desktop tool. It requires a viewport of at least 1024×720 CSS pixels. Below
either threshold the shell is not rendered: a notice carrying
`data-testid="unsupported-viewport"` states the minimum instead, so the application never
degrades into a clipped mobile layout.

### Application shell

`data-testid="app-shell"` fills the viewport exactly. It contains, in order:

|Region|Test hook|Role|
|---|---|---|
|Mode rail|`mode-rail`|Five labeled mode tabs and their Lucide icons|
|Sidebar|`sidebar`|Contextual navigation for the active mode|
|Workspace|`workspace`|The open surface; absorbs all remaining space|
|Status bar|`status-bar`|Connection, project name, lane count, issues state, watchdog, versions, reload|

The status bar stays visible while panes resize, and the document itself never scrolls
vertically or horizontally. Each mode's panel keeps its scroll position, focus, and open page while
another mode is shown.

### Buttons

Every button in the interface is the one primitive in
`.devboard/client/lib/components/ui/button.svelte`. A component never renders its own `<button>`
element; a bespoke control such as a sidebar row, a choice, a palette item, or a status item uses
that primitive's `bare` form and keeps its own class and geometry. `IconButton` is the square icon
form built from the same variant table, and `CommandButton` composes the primitive for a control
that performs a dashboard action; it renders no button of its own, and a control it wraps that
carries no content of its own shows the resting label it was given.

- An activation paints a pressed fill immediately, from pointer-down until pointer-up and while
  `Enter` or `Space` activates the control, in both the dark and the light theme. The pressed rule
  reuses existing role tokens and adds no color token.
- A control whose activation performs a dashboard action replaces its visible label with the
  present participle of its own verb followed by `…` — `Start` → `Starting…`, `Save` → `Saving…`,
  `Check` → `Checking…`, `Crawl project` → `Crawling…` — carries `aria-busy="true"`, and
  takes no second activation from a pointer or the keyboard while it waits.
- Busy ends when the confirming server state arrives, and the control then renders the resting
  label from that state. No control flips a domain flag to fake immediacy.
- The background-agent Start and Stop controls latch the agent's accepted-frame count, so any
  answering `agentState` releases them — including a refusal snapshot whose `notice` changed but
  whose lifecycle did not. A `starting` frame releases them the same way.
- A control that only changes client state — a mode switch, a tab, an accordion, the palette, a
  notification dismiss, a dialog cancel — never enters busy and shows the pressed fill only. A
  disabled control never enters busy and keeps its 45% opacity.
- A 28px icon control that dispatches a command sets `aria-busy="true"` and changes its accessible
  name and `title` to the busy phrase (`Reloading…`, `Filing issue…`), keeping its square and
  adding no inline text.
- If no confirming state arrives within 10 seconds, the control returns to its resting label and a
  `role="status"` notice beside it states that the action received no answer and names the action
  in words. The notice is dismissed by its own control or by the next activation of that control.
- A control that refuses locally — a validation error, or a socket that would not take the
  envelope — dispatches nothing, so it never enters busy and never shows that ceiling notice; its
  own refusal message is the answer. A save that nobody asked the server for is never reported as
  an unanswered action.

A control added later follows the same rule: use `Button`, or `CommandButton` when it dispatches,
pass its resting label, and let the primitive paint the pressed fill and own the busy word. A raw
`<button>` in a component is a defect.

### Mode rail

The 72px rail presents exactly five modes in this order as `role="tab"` controls:
`data-testid="mode-goal"`, `data-testid="mode-issues"`, `data-testid="mode-flow"`,
`data-testid="mode-discover"`, and `data-testid="mode-devboard"`. Each is a 64×52px control with a
Lucide icon above a visible 10px uppercase label (`Goal`, `Issues`, `Flow`, `Codebase`,
`Devboard`), an accessible name that also names the shortcut, `aria-selected`, and `aria-controls`
naming its workspace panel. The labels never collapse to icon-only and never overflow the tab at
the 1024×720 boundary. A fresh profile starts on Goal. Clicking a tab or pressing Alt+1, Alt+2,
Alt+3, Alt+4, or Alt+5 changes only which mounted view is shown; it never issues a request.

The sidebar has no header: it starts with the active mode's navigation, because the rail already
names the mode and the status bar names the project.

### Sidebar

The sidebar is always visible and has no hide control or collapse shortcut. It is initially 300
CSS px wide, constrained to 200–600 CSS px, and resized by dragging its separator or pressing the
arrow keys with that separator focused. Double-clicking the separator restores the default width.
The width survives a reload.

- **Goal** lists the goal workspace surfaces, one **Skills** entry carrying the prepared-skill
  count that opens the prepared-skills table, the pending ADR records (title, status, next marker,
  file), and the lifecycle lanes. The entry never nests a per-skill menu, and the ADR records
  group is absent while no record is pending.
- **Flow** lists the workspace surfaces — Implementation, the Decision board followed by its
  decision entries, Flow goal, and History — and the session and PR state. Selecting a decision
  opens it beside its diff; it never navigates to the changed-files list.
- **Devboard** carries the **Background agents** group — Auto Scout, Watchdog, Design System,
  MCP optimizer, and Release Train — then exactly five `data-testid="devboard-tab"` entries: `MCP
  tools` (`data-command="devboard.tab.tools"`), `OMP commands`
  (`data-command="devboard.tab.commands"`), `Skills` (`data-command="devboard.tab.skills"`),
  `Complexity` (`data-command="devboard.tab.complexity"`), and `Resources`
  (`data-command="devboard.tab.resources"`), in that order.
  Each agent entry opens its page; the last five open the read-only MCP tool list, the OMP command
  list, the Skills table, the complexity dashboard, and the resource budget.
  No entry is repeated per tool, per command, per skill, or per recorded date, so adding or
  removing one never changes the menu. No tool, command, skill, or file name appears in the
  sidebar.
- **Codebase** lists the overview, glossary, and contribution sections, the six skills under their
  own group, and warnings only while at least one exists. The glossary entry carries the published
  term count, omitted while that agent is running or waiting on a question with no term published
  yet, so a crawl's starting point never reads as a project fact. A skill carries a `generated`
  state silently and shows `edited` or `missing` as trailing meta, so an exception is visible
  before the page opens. The Glossary entry is a plain section link: it has no disclosure control
  and no nested per-term menu. Switching to a saved target shows that target's own read-only skill
  text after its entered scope starts empty.

Selecting an entry opens or focuses its workspace surface. Informational entries open the
surface that holds the same facts. The Flow overview opens with the read-only flow goal, which
takes the full page height; while a goal interview is running the panel collapses to its header.
The `flow-goal-active` interview block follows it only while the interview holds a pending
question, so an answered interview leaves no empty panel behind. The implementation activity
moves to the pinned activity bar, so the overview keeps the read-only goal, the pending
implementation question, decisions, files, blockers, and verification.

### Delivery mode

The Devboard sidebar renders a `Delivery mode` group immediately above `Background agents`. It is
a per-repository switch with two options: `Merge to main` (the default) and `Open pull request`.

- The value lives in the dashboard's per-repository state file under `STATE_DIR` as
  `deliveryMode`, one of `merge` or `pull-request`. `PUT /delivery-mode` (command
  `setDeliveryMode`, body `{"mode": "merge" | "pull-request"}`) persists it and answers the whole
  `project` payload, which carries `deliveryMode` and `deliveryModeAvailability`
  (`{state: "enabled" | "disabled", reason: string | null}`). An unknown value changes nothing.
- The switch is available only on host projects. A harness source checkout stays visible but
  disabled, reports `Delivery mode applies to host projects; this project is the harness source
  checkout.`, keeps the effective mode `merge`, and refuses a `pull-request` save. The saved value
  is never rewritten by the gate.
- The mode applies to runs started after it changes. `merge` keeps the existing behavior: the
  Issues implementation lands with `devboard land` and closes its issue; the Design System
  commits and pushes its documents to the integration branch.
- `pull-request` never advances the integration branch. The Issues implementation pushes
  `devboard/issue-<number>-<run>` and opens one ready, non-draft pull request whose body carries
  `Closes #<number>`; the issue stays open. The Design System pushes `devboard/design-<cycle>` and
  opens one ready pull request for its two documents. A refused push or creation fails the run
  and never falls back to a merge.
- The Issues worker maintains every agent-opened request on a periodic cadence. It keeps a
  maintenance record per request under `delivery/<repo-key>/maintenance.json` with the request,
  head commit, last handled review comment id, last observed check state, last mergeable state,
  state, and the mode it was opened under. A due check starts no agent when nothing changed. A new
  review comment, a failing required check, a conflicting base, a merge, or a close-unmerged
  transition starts exactly one maintenance run, which appears in the Issues run history and
  names the issue or documentation entry and the request.
- Required checks decide the fix path: a failure starts one run that pushes a new commit to the
  same branch; a pending check starts none. Every new actionable review comment gets one reply of
  at most 600 bytes; a thread the agent addressed or explicitly refused is resolved, and an
  unanswered thread stays unresolved. A conflicting branch integrates its base with a non-force
  push; nothing force-pushes or rewrites a published commit.
- Merged closes the issue and settles the record `merged`; closed-unmerged settles it `closed`,
  returns the issue to the queue, and the next run uses a new branch and a new request. The
  maintenance path never merges a pull request; the operator merges.
- Runs carry `pullRequest: {number, url, state}` in the Issues run record and row. A GitHub or
  Gitea origin is supported; a GitLab origin keeps the Issues console's existing preflight
  refusal. Flow, Goal, Codebase, Release Train, Deploy on main, and `devboard land` keep their
  behavior; an agent-opened request reaches Deploy on main only after the operator merges it to
  the served `main`.

### Workspace page

Each mode shows exactly one page at a time and renders no tab strip. Opening an ADR, a Flow
decision, changed file, or checkpoint, or a Codebase skill page replaces the visible page; the previous
selection is reachable again from the sidebar or the palette. Close controls inside a page return
to an empty page; no document page carries unsaved state, so closing one never asks to discard
anything.

The Devboard page is `data-testid="devboard-workspace"` and holds
`data-testid="mcp-tools-list"`: one compact `data-testid="mcp-tool"` row per tool the Devboard MCP
server answers `tools/list` with, carrying `data-tool="<tool name>"` and rendering the tool's name,
its title, its description verbatim in catalog order, and a `data-testid="mcp-tool-invocations"`
count with `data-invocations="<count>"` and an `N invocation` or `N invocations` label. The page
reads server-provided data only: it renders no button, input, copy control, or link, issues no
`tools/call`, writes no clipboard, and adds no roster of its own, so adding or reordering a
catalog entry changes the page on the next server start with no client-source edit. The catalog
and its counts arrive through the dashboard's existing read-only `getMcpTools` command; no HTTP
route or second socket is involved. While the socket is open the page asks for that frame every
five seconds, so counts follow calls a peer makes without a reload.

### OMP commands page

The `OMP commands` sidebar entry opens the Devboard mode's read-only command catalog. OMP loads
slash commands from the repository's `.omp/commands` root, one `<name>.md` per command, so the page
reports exactly what a live OMP session started at that root would offer. It renders one
`data-testid="omp-commands-list"` and one `data-testid="omp-command"` row per command, carrying
`data-command="<name>"` and showing its invocation as `/<name>`, its frontmatter description
verbatim, and its `argument-hint` in a `data-testid="omp-command-argument-hint"` element when it
has one. A command the package ships carries a visible `Managed` label in a
`data-testid="omp-command-managed"` element; a host-authored command carries none. The name is also
the family mark. A name beginning `background-agent-` carries a `Background agent` label in
`data-testid="omp-command-background-agent"`, a name beginning `discover-` carries a `Discover`
label in `data-testid="omp-command-discover"`, a name beginning `flow-` carries a `Flow` label in
`data-testid="omp-command-flow"`, and a name beginning `goal-` carries a `Goal` label in
`data-testid="omp-command-goal"`. The family labels render before `Managed`, in one trailing group
whose order is Background agent, Discover, Flow, Goal, Managed. The conventions are
`background-agent-<slugified agent name>` for a command a background agent's peer runs,
`discover-<functionality>` for a command in the Discover functionality, `flow-<capability>` for a
command a Flow peer runs, and `goal-<capability>` for a command a Goal peer runs. Managed rows lead
the list and each group follows the command name. A non-Markdown file and a directory, even one
named `<name>.md`, produce no row, and an empty or missing root states that no commands are
installed. The page renders no button, input, copy control, or link: a slash command
exists only inside a live OMP session, so the dashboard reports the catalog and never claims to run
one. The rows arrive through the `getOmpCommands` operation and the server's `ompCommands` frame;
opening the page reads it once and asks again every 30 seconds while it is open.

### Skills page

The `Skills` sidebar entry opens the Devboard mode's other page. It renders one
`data-testid="skills-table"` table with three columns: skill, enabled, and actions. Each row
carries `data-testid="skill-row"` and `data-skill="<name>"`; its first cell holds one
`data-testid="skill-disclosure"` button naming the skill verbatim, its second cell holds exactly
one `data-testid="skill-enabled"` checkbox, and its third holds at most one delete control. A
built-in row carries a visible `Managed` label, and a prepare-family row carries one
`data-testid="delete-skill"` control with accessible name `Delete <skill>`. Built-in,
Discover-generated, hand-authored, portable, and symlinked rows carry no delete control, and no row
carries a description. A skill whose frontmatter names the Discover family carries a
visible `Discover` label in `data-testid="skill-discover"`, distinct from the `Managed` label a
built-in package skill carries. Managed rows lead the table: every built-in row renders above
every other row, and each of the two groups follows the skill name, so the package's own skills stay
at the top however the server orders its frame. Rows come from the two roots OMP loads: a skill
directory holding a `SKILL.md` under `.omp/skills` or `.agents/skills` appears whether
hand-authored, prepared, Discover-generated, portable, or reached through a symlink, while a name
only a Discover manifest carries and no directory backs produces no row. A name both roots carry
renders once, from `.omp/skills`, and every `.agents/skills` row is host content: it carries no
`Managed` label and is never deletable, whatever its frontmatter says.

One click on a prepare-family row's delete control opens a `Delete skill` confirmation naming the
skill; cancelling it dispatches nothing. Confirming removes the whole `.omp/skills/<name>/`
directory, and the row leaves the table the moment the command dispatches, without waiting for the
server and without a reload, so a reload afterwards keeps it gone. Deleting removes exactly that
skill's name from `skills.ignoredSkills` when it is there and writes no other settings key or
exclusion entry; deleting an enabled skill writes no settings entry at all. The server refuses the
command for a built-in, Discover, hand-authored, symlinked, or non-installed name, and for every
name while Goal or Flow work is active; a refusal leaves the directory, the settings file, and the
row in place, because the authoritative frame that answers every attempt restores the row it had
hidden. Creating a directory still adds its row after the next page load, and the sidebar entry
count never changes.

Rows are collapsible. Clicking a row anywhere outside the checkbox, clicking its disclosure
button, or focusing the row and pressing Enter or Space expands it: one
`data-testid="skill-content-row"` follows, carrying one `data-testid="skill-content"` region with
the row's `data-skill` whose content is that skill's `SKILL.md` body rendered as sanitized
Markdown, with the YAML frontmatter omitted. The whole `SKILL.md` arrives on the row itself with
the `installedSkills` frame, beside the name and enabled state, so expanding one asks for no
second read, route, or file. Only an expanded row renders a content row; the same click, button,
or key collapses it and removes that row. A checkbox click toggles the exclusion and never
expands the row. The table's collapsed text carries no skill body.

A fresh skill starts checked. Unchecking one adds exactly its name to `skills.ignoredSkills` in the
project-level OMP settings at `.omp/settings.json`, the file a plain `omp` session at the
repository root reads, so every OMP session, Task subagent, and dashboard-launched agent started
there omits that skill; checking it removes exactly that name and leaves every other entry as it
was. The skill stays installed with its bytes, row, and `SKILL.md`, and the exclusion survives a
page reload, a dashboard restart, a harness update, and a rerun of `.devboard/install.sh`, which
never copies that file. A toggle applies to sessions and runs started afterwards; opening the page
starts no agent, and a toggle never stops, restarts, or edits a skill or a live run.

### Complexity page

The `Complexity` sidebar entry follows `Skills` and opens the Devboard mode's complexity page,
`data-testid="complexity-page"`. Every figure on it comes from a recorded daily snapshot of this
harness's own application source: `.devboard/crates/**/*.rs` and
`.devboard/client/**/*.{ts,svelte}`. Test files (`*.test.*` and every `tests/` directory), `target`,
`node_modules`, `dist`, `.tmp`, and `public` are never read. The analyzer is a deterministic token
scanner inside the dashboard process: it needs no parser, external binary, network call, or
runtime dependency, and two analyses of the same unchanged tree produce the same values.

One snapshot records three levels. Per function it records cyclomatic complexity (1 plus the
language's decision points in its own body: `if`, `for`, `while`, `loop`, `match` arms, `&&`, and
`||` in Rust; `if`, `for`, `while`, `do`, `catch`, `case`, `&&`, `||`, `??`, and a ternary `?` in
TypeScript and Svelte), source length in lines, maximum brace-block nesting, and parameter count.
Per file it records non-blank, non-comment lines of code, function count, duplicated-line ratio,
and a maintainability index clamped to 0-100 and derived from Halstead volume, mean cyclomatic
complexity, and lines of code. Per project it records file count, function count, total lines of
code, mean and maximum cyclomatic complexity, the number of functions above cyclomatic complexity
10, the duplicated-line ratio, and the mean maintainability index. A line counts as duplicated when
its normalized tokens (comments removed, at least four tokens) appear more than once across the
analyzed set.

The page renders `data-testid="complexity-summary"` with the latest snapshot's date, its recording
timestamp, and the recorded-date count; one `data-testid="complexity-card"` per project metric with
`data-metric` and the latest `data-value`; one `data-testid="complexity-series"` per project metric
with `data-points`, one `data-testid="complexity-series-point"` per recorded date carrying
`data-date` and `data-value`, a `data-testid="complexity-series-latest"` marker on the newest
point, and a `data-testid="complexity-series-change"` stating the metric's signed move from the
first recorded value to the newest one (`0` when it did not move, empty while the window holds one
day); and one `data-testid="complexity-file-table"` whose `data-testid="complexity-file-row"` rows
carry `data-path` and one `data-testid="complexity-cell"` per per-file metric. The metric rows share
one grid — name, chart, newest value, change — and the recorded dates appear once, in the axis under
the chart column, instead of repeating under every series. Each series is scaled to its own range,
so a changed value between two dates moves its point and its line direction; the change figure is
what states how far it moved. With no recorded snapshot the panel draws no series and states that
the history is loading or that none has been recorded. Clicking any `data-testid="complexity-sort"`
header orders the table by that column, and a second click reverses it; the default order is the
file path.

Snapshots live in `<stateDir>/complexity/<24-hex project key>/<YYYY-MM-DD>.json`, the same project
key the journal and dashboard state use, and nowhere else. The server records exactly one snapshot
per UTC calendar day: at server start and whenever the UTC date changes while it runs, it records
that day when and only when no file for it exists. A restart, a page open, a reload, a reconnect,
or a later check on the same day writes no second file, which needs no background worker,
detached process, or service. `DEVBOARD_COMPLEXITY_NOW` pins the analyzed instant for a fixture
host or a verification run; the real clock is used when it is unset or unparseable.

A reload restores the active mode, each mode's open page, sidebar and split sizes, and theme. All
of that state lives in `localStorage`; none of it is sent to the server. A layout snapshot written
before Devboard existed still restores every stored mode and page; Devboard starts on its default
`MCP tools` page.

### Resources page

The `Resources` sidebar entry follows `Complexity` and opens `data-testid="resources-page"`, the
resource governor's settings. Four `type="number"` inputs — `resource-max-agents`,
`resource-memory-high`, `resource-memory-max`, and `resource-reserve` — edit the effective values,
`resource-build-dir` is one `type="text"` path, and `resource-save` sends one `setResources`
command with all five. The page never sends an invalid draft: max agents must be 1–64, memory max
at least 128 MB, memory high 64 MB through memory max, and the reserve 64 MB up to but below memory
max; the server also refuses a memory max whose sum with the reserve exceeds the host's
`MemTotal`, so the reserve stays free. The build directory is the project directory when empty and
otherwise an absolute existing directory, and the server is the only validator of the path. The
refusal renders in a `role="alert"` paragraph beside the form. A save confirms through
`SaveFeedback` scope `resources.budget` only after the server broadcasts the frame that follows
it. The save answers after the settings write, not after the slice: the governor leaves the
slice's memory marks to an applier that reads the budget in force at apply time, so two saves in
flight converge on the newest values and the live panel shows them on a later frame. The slice's
owning dashboard is named in the unit description; a second dashboard, a worker,
or a CLI only joins it and never rewrites its budget.

The page asks for `getResources` when the connection opens and renders every `resourcesState`
frame. Its header names whether the budget is saved settings or derived defaults, and
`resource-unsaved` marks inputs that differ from the effective values. The live panel is read-only:
`resource-live-agents`, `resource-live-exempt-agents`, and `resource-live-available` always render,
while the slice's `resource-live-high`, `resource-live-max`, and `resource-live-current` render only
when the slice exists. `resource-live-agents` counts the peers that hold the global cap, and
`resource-live-exempt-agents` counts the live Discover peers outside it, so the two together cover
every live peer. A Discover peer is never a cap holder and never appears in a cap deferral. A frame
whose effective or live figures are not finite non-negative numbers or whose `buildDir` is neither
a string nor `null` is dropped, so no label ever shows a value the server did not send.

The build directory is where cargo output goes: empty keeps each checkout's own `target/`, and a
path makes every process the dashboard starts export `CARGO_TARGET_DIR=<root>/<checkout>`, with the
checkout's own directory name (a `.devboard` harness directory answers with the checkout that holds
it). Agent peers, background workers, detached run owners, and the publish and release-suite cargo
runs all read it; two checkouts therefore never share a cargo lock or each other's fingerprints.
The path reaches a running dashboard's next spawn without a restart, and the ordinary build pass
removes a build root's directory once its checkout is gone. Forge CI jobs are outside the
dashboard's process tree and keep writing wherever their workflow says.

### Single-agent activity bar

Every page whose work is exactly one agent leads its workspace with the same pinned bar. It is
the first element of the page, outside every scrolling region, spans the workspace width with the
standard 8px horizontal padding, and stays fully visible while the page content scrolls. Switching
tabs or modes replaces its content with the new page's agent and collapses it.

The surfaces are the four background-agent pages (`agent-page` for `scout`, `watchdog`, `design`,
and `mcp-optimizer`), the Discover agent pages (`discover-agent`), the Discover run pages
(`discover-panel` for overview, glossary, skill, and warnings), the Goal lane page
(`lane-header`), the Goal single-record page (`record-header`), the Issues focus tab
(`issues-agent-focus`), the Flow overview (`flow-view` overview), and a Flow conversation
(`flow-conversation`). Pages that can host several agents at once — the Goal implementation
overview, the Issues overview, the Issues Agents grid, Drafts, the Queue, and Runs — keep their
current fleet controls and render no bar. The Goal decision-records, document, and skills pages,
the MCP tools page, and the Flow decision board, checkpoint, and file pages also render none, and
a page with no attached agent renders none.

Collapsed, the bar is one row. `data-testid="agent-activity-dot"` carries no visible text and
`data-state` `running`, `idle`, `succeeded`, `failed`, or `stopped`;
`data-testid="agent-activity-last"` shows the newest non-empty activity line on one line with an
ellipsis and the complete line in its `title`, or the muted `No activity yet.`;
`data-testid="agent-activity-toggle"` carries `aria-expanded`; `data-testid="agent-activity-control"`
holds at most one existing start/stop control; and `data-testid="agent-activity-question"` appears
only while the page's agent waits for an answer. The collapsed row never shows a run identifier,
`Run in progress`, `Running`, `started …`, or a lifecycle badge.

While running, the dot uses the accent token and a continuous 1.8-second pulse, and hovering or
focusing it reveals the current run's ISO 8601 start time in the `title` and the accessible name.
Any other state uses the muted-foreground token and does not animate; no start time is claimed
while idle. Under `prefers-reduced-motion: reduce` the pulse is removed while the running color and
`data-state` remain.

Activating `data-testid="agent-activity-toggle"` expands an inline
`data-testid="agent-activity-log"` below the row, inside the same docked region and above the page
content. It holds every retained activity line, newest last, in a scrollable region that follows
the newest line only while the operator is at the bottom. Activating the toggle again collapses it;
another tab, mode, or a reload starts collapsed. The expanded panel never contains a run identifier.
The lines follow the polled snapshot inside one scan, not only when a new scan starts, so a running
agent's output appears as it is written; a snapshot the poll has not caught up with yet never
truncates lines a streamed delta already applied.

Each existing control moved into `data-testid="agent-activity-control"` keeps its test id, command,
label, disabled conditions, title, and effect, and the page no longer renders a second copy:
`agent-start`/`agent-stop` for background agents, `discover-start` and `discover-stop` on the
Discover Overview, and `discover-agent-start`/`discover-agent-stop` for a Discover agent card and
for the Glossary page, which start and stop the agent that owns them, the Goal record `start`, and
`start-flow-implementation`/`stop-flow-implementation` for the Flow overview. A Discover skill page
is a published artifact: it carries no start or re-run control, only `discover-agent-stop` while
the agent that authors it runs, so re-running that agent stays on its own Discovery page. The
Discover warnings page follows the seven-agent suite and carries no control. The Goal lane, the
Issues focus tab, and a Flow conversation show no bar control. `create-flow-goal` remains a page
action. Moving a control never adds a backend command or a per-agent Stop.

The removed page content is `discover-run-tag`, `discover-agent-run-tag`, `discover-agent-status`,
`agent-lifecycle`, `agent-detail`, `issues-agent-focus-run`, `issues-agent-focus-run-id`,
`issues-agent-focus-run-started`, `issues-agent-focus-activity`, `lane-status`, `lane-activity`,
`flow-status`, `flow-activity-section`, `flow-goal-activity`, and `flow-conversation-activity`.
Titles, identity, questions and answer forms, errors, notices, interrupted banners, agent settings,
filed issues, record facts, Flow messages and conclusions, and Discover artifact warnings stay in
the page. The left mode rail and the footer status bar are unchanged.

### Split panes

PaneForge groups provide the sidebar/workspace split and the workspace/detail split used by Flow
decisions and diffs and by the Codebase skill detail. Separators are focusable, carry
`role="separator"` with `aria-orientation`, `aria-valuemin`, `aria-valuemax`, and `aria-valuenow`,
resize by drag and arrow keys, reset to their defaults on double-click, keep both panes at least
160 CSS px wide, persist their sizes, and never cover the status bar.

### Command palette

Ctrl/Cmd+K opens `data-testid="command-palette"`. It has a search input
(`command-palette-input`) and command items (`command-item`), filters as you type, moves with
ArrowUp/ArrowDown/Home/End, runs with Enter, closes with Escape, and restores focus to the
previously focused element. Every actionable control carries a stable `data-command`, and the
palette exposes the same command ids; disabled commands show the same reason as their control.
Commands that need text focus the relevant input rather than inventing a value.

The palette covers navigation, opening every record, lane, decision, file, checkpoint, term, and
skill, lifecycle start/pause/resume/stop, Goal commands, Flow goal and decision editing, Flow
start/stop and PR actions, Codebase start/stop and skill editing, the theme toggle, reset layout,
reload when stale, and the `Report UI issue`, `Remove element`, and `Redesign element` actions
(`app.report`, `app.remove`, `app.redesign`, and `app.report.cancel`).

### Keyboard shortcuts

|Shortcut|Action|
|---|---|
|Ctrl/Cmd+K|Open the command palette|
|Alt+1 / Alt+2 / Alt+3 / Alt+4|Switch to Goal / Issues / Flow / Codebase|
|Escape|Close the palette, dialogs, and overlays|

Shortcuts are inert while text is being typed, except palette and Escape. Every shortcut
is listed in the palette or in the control's tooltip. Focus rings are always visible; dialogs
trap focus and restore it on close.

### Theme

A fresh profile starts dark with `data-theme="dark"` on the root element, regardless of the OS
preference. The status-bar control and the palette toggle between dark and light; the choice
persists and an inline head script applies it before the first paint, so there is no wrong-theme
flash. Both themes define every token used by the shell, tables, document views, terminals, diffs,
status indicators, and overlays. Body text and muted text meet 4.5:1 contrast; interactive
borders and focus rings meet 3:1; no state is conveyed by color alone. `prefers-reduced-motion:
reduce` disables nonessential transitions.

### Dense data views

TanStack Table renders the ADR record list and the Discover command, testing, architecture,
dependency, unknown-field, and glossary tables. The ADR table keeps title, status,
pending or resolved state, next marker, file, and decision summary; selecting a row opens its
detail page without navigating away. Body and table text is 12–14 CSS px, paths, code, diffs,
terminal output, and IDs are monospace, one-line data rows are at most 32 CSS px tall, and wrapped
data rows stay within 120 CSS px. The shell uses
the full viewport with no application max-width.

### Source-only marker

A control that exists only while Devboard serves its own harness source checkout carries one
shared marker: `data-testid="source-only-marker"`, the word `devboard`, the tooltip
`Only available when Devboard serves a harness source checkout`, the `.badge` primitive with no
tone, and `SourceOnlyMarker.svelte` as its only implementation. It is a child of its region header
immediately after the title, and a trailing count or subtitle stays on the header's trailing edge.
Codebase's manual-testing target panel header carries it; an installed host renders no marker
anywhere. Agent prompt sections never carry it: they are read-only in every host.

### Read-only documents and terminals

Every instruction document is displayed as the exact bytes on disk, never as an editor. The
Goal document renders `GOAL.md` in `data-testid="goal-text"`; the Flow goal renders the session
goal in `data-testid="flow-goal-text"`; the Flow decision board renders `decision-board.md` in
`data-testid="flow-decisions"`; and a Discover skill renders its live `SKILL.md`, or the
generated baseline while that file is missing, in `data-testid="discover-skill-text"`. Each is a
scrollable monospace `<pre>` region with an accessible label. None contains a `textarea`, an
`input`, a `[contenteditable]` node, or an editor decision, and none exposes a Save, discard, or
restore control, a dirty marker, or Ctrl/Cmd+S.

Documents change only through agents: `create-goal` and `revise-goal` run the goal agents,
`create-flow-goal` runs the Flow goal interview, the server appends a Flow decision conclusion to
the decision board, and the Discover agents publish their skills. The Goal document page fills
the workspace with the read-only text, and its footer keeps the Revise goal action without any
guidance field. Flow diffs remain rendered by `diff2html`; the client never parses unified diff
hunks.

Save controls remain for the settings that are not documents: an agent's cadence and limits and
a provider subscription. Each reports its confirmed write with the shared transient
`data-testid="save-feedback"` status beside that control. Only the confirmation mounted beside
the Save control that sent the write renders; it replaces the previous confirmation and clears
itself after three seconds. It appears only after the server confirms the exact value it
persisted; a refused or invalid save keeps its existing inline error or alert and shows no
confirmation.

xterm.js renders read-only Goal current activity and history. Every single-agent page instead
shows its activity through the shared activity bar. Terminals preserve ANSI output, are
selectable and copyable, auto-scroll unless the developer scrolls away, keep a bounded
scrollback, and expose their full buffer to assistive technology.

### Notifications and status bar

Server errors and notices appear in the notification region (`data-testid="notifications"`) with
severity, the subsystem or the exact agent label that raised them, text, and dismissal. Each card
closes itself after five seconds; every entry stays in the history opened from the status bar.
An error card files one UI issue by itself through `/reports`, with no operator click: the issue
carries the notification's text, severity, source, raise time, the card context, and the fixed
instruction `Investigate this error and fix it if it is needed.`, and the card links to it as
`Open issue`. The filing is keyed by the notification's severity, source, and text, so a repeat in
the same page session, a second window, and a later raise of the identical error inside the
server's 24-hour key retention all link to the issue already filed and file nothing. Warning
notifications keep the `File issue` button and file one issue per click. When automatic filing
fails, or reporting is disabled because the dashboard is a host project or `DEVBOARD_GITEA_URL` is
absent, the card reads `Issue not filed:` with the reason and reveals the `File issue` button
again, so a retry files the issue and replaces the message with the issue link.
A filing is one forge write, and a forge answers an issue creation in seconds when it is busy, so
`POST /reports` never waits for it: the server records the report, answers `202` with the record's
own `Location` and `links.report.href`, and files the issue on its own runtime. The record is
`FILING` until the delivery settles, then `FILED` with `links.issue.href`, or `FAILED` with the
reason the card shows. `GET /reports/{id}` serves that record, and a page re-reads it at its own
refresh cadence until it settles. A record a stopped dashboard left `FILING` is answered `FAILED`,
and a `FAILED` key is filed again under the same record.
Notifications never replace mode content or steal focus, and several arrivals are all retained.
Flow blockers and verification results also remain in their mode context. A Discover failure stays
on the Codebase surface and is not repeated as a notification card: a run failure on its agent's
card, every other failure in the notice stack above the page.

### Background latency guard

Every operator-initiated REST action and every operator-initiated `POST /reports` or
`POST /goal-proposals` runs under a background 1000 ms latency budget, and so do the six
first-paint reads a page load sends (`listRecords`, `getGoal`, `getSkills`, `getProject`,
`getVersion`, `getProviders`). Those six are the page's first requests: nothing else is issued
before them, not the mode reads an open replays and not a read a surface dispatches as it mounts
while the page is still connecting. They hold the page's first six browser connections, so a slow
mode read never queues one of them behind it. Every mode read — the open's replay and a page's own
mount-time read alike — is queued rather than issued, so it takes the first freed connection
instead of the back of the replay. An action is complete when its first
answer arrives — the frame that answers it, or the response to the request that carried it,
whatever its status. A frame for another action or a broadcast does not complete it. A request
that never answers keeps its budget and still files, so a lost or refused connection, a problem
document, and a 304 file nothing while an unanswered read is still reported. The guard is
observational: it never changes the 10-second command ceiling, a server timeout, a retry
schedule, a polling interval, the busy control, or the request lifecycle. It does not dismiss a
busy state, clear a control's timer, or abort a request. An operator `POST /reports` is complete
at the accepted record: the wait for the issue is the background delivery the server owns, and
the page reads that record again until it settles.

Reads are page-scoped and per-resource: one client scheduler owns every recurring read, and a
resource is read only from a surface that shows it, at the cadence that surface earns. The
always-mounted chrome — the status bar, the mode rail, and the sidebar — keeps the slow
background poll; the workspace body the active mode renders polls its own tab's resource at its
page cadence; a run the open page shows polls at one second while it reports itself running or
paused; a closed surface issues nothing; a hidden document issues nothing; and opening a surface
reads it at once instead of waiting for a tick.

| Resource | Background | Open body | Live run |
|---|---|---|---|
| `GET /version` | 30 s | 30 s | — |
| `GET /project` | once per connect | once per connect | — |
| `GET /goal` | 10 s | 2 s | — |
| `GET /issues` | 10 s | 2 s | — |
| `GET /flow` | 10 s | 2 s | 1 s |
| `GET /discover` | 10 s | 2 s | 1 s |
| `GET /goal-drafts` | 10 s | 2 s | — |
| `GET /records` | 10 s while Goal mode is visible, else 0 | 10 s | — |
| `GET /skills` | 10 s while Goal mode is visible, else 0 | 10 s | — |
| `GET /agents` | 60 s | 5 s | 1 s |
| `GET /providers` | 60 s | 60 s (dialog) | — |
| `GET /mcp-tools` | 0 | 60 s | — |
| `GET /resources` | 0 | 30 s | — |
| `GET /installed-skills` | 0 | 30 s | — |
| `GET /complexity` | 0 | 30 s | — |
| `GET /issues/runs/{run_id}` | 0 | 0 | 1 s |

The table is the client's `RESOURCE_CADENCE_MS` in `.devboard/client/lib/cadence.ts`: every GET
the client registers has a row, and no resource falls back to a default cadence. Every read the
page issues for itself — a scheduler tick's read, an open's read, and a surface's own read alike —
keeps at most three of the browser's six origin connections in flight, starting the next one as
an answer frees its slot. A tick that dispatched its whole registry at once took all six, so the
read the operator waited on queued behind the page's own refreshes: the server answered
`GET /providers` in 5 ms while the page measured 842 ms. Three connections stay free for an
operator action and the bundle's own requests.

A scheduled refresh, a surface's repeat read, and every send issued while the connection is
restarting, awaiting a replacement, or reconnecting are excluded; a reconnect clears every
pending action without filing. A send a surface repeats on a timer is a refresh, not an operator
action.

At 1000 ms unanswered the guard raises one notice-severity card naming the action and the budget
and files one issue through the existing `/reports` path. A confirming response at 999 ms files
nothing; no frame at 1000 ms files exactly one issue; a frame at 1001 ms neither cancels nor
duplicates that filing. The report's first line is
`Slow UI action: <label> exceeded the 1000 ms budget.`, which becomes the issue title under the
server's `[ui] ` prefix, and the report names the wire command or endpoint, the action's subject,
the route, the 1000 ms budget, the ISO dispatch time, and the captured UI context. It closes with
exactly this instruction:

`Do not hide this slowness with a UI trick. Do not add optimistic rendering, a spinner, a
skeleton, a cache, a debounce, a retry, a longer timeout, or a relaxed budget. Reproduce the same
action, measure which part of the system consumed the time, find the root cause, and fix it
systematically. Add a regression test that fails on the slow path. Do not remove, raise, or bypass
this detector.`

The report stays inside the server's 8000-unit bound. The action identity is
`<command or endpoint>|<subject>|<route>`, where the subject is the field that confirms the
command — `path` for a goal-draft command, `id` for an agent command, `runId` for a run read — so
the frame that answers the action is the one whose subject equals the action's. A command with no
declared confirming field reads the first present of `id`, `run_id`, `path`, `name`, or `url`, and
none makes the subject empty; elapsed time and timestamp are not part of it. Two breaches of one
identity in a page session post once and show one card,
while a different identity gets its own card and POST. Every filing sends an `idempotency-key`
derived from the identity, so a reload or a second page uses the same key and the server's
24-hour replay cache returns the issue already filed instead of creating a duplicate. Until the
first version frame states whether reporting is available, a breach files; a resolved disabled
capability sends no request. After the POST resolves the card exposes `Open issue` with the
returned issue URL and no `File issue` control, and the card stays in notification history. With
reporting disabled the guard sends no request and the card states
`Issue not filed: reporting is disabled.` with no link. A failed POST states
`Issue not filed: <detail>` and offers a `File issue` retry that replaces the message
with the issue link; the guard never monitors its own filing request.

The status bar's OS notifications control (`os-notifications`) is a separate channel, off by
default. Its first click asks the browser for notification permission; after a grant it reads
`OS notifications on`, after a denial or a blocked site it reads `OS notifications blocked`, and
a dismissed prompt leaves it off. While it is on, the open dashboard raises one OS
notification per pending agent question in Goal, Codebase, Flow, and Issues — a lifecycle lane,
a manual run, goal creation, revision, skills preparation, a Discover agent, a Flow session,
Flow goal creation, a Flow conversation, or an issues draft elaboration — carrying the dashboard's
name, the asking surface's label, and the question itself. Repeated snapshots, polls, and
reconnects never repeat a question, a question already pending at load raises one after the first
state arrives, and answering one raises nothing. The notification is informational: clicking it
navigates nowhere. The on choice is stored in the browser profile; permission is always read from
the browser, and a denied or blocked site leaves the dashboard usable with its own question UI
unchanged. No service worker, push subscription, server endpoint, or external notifier is
involved, so with no page open nothing is raised.

The 26px status bar is two groups. The left group states the server connection, the
project's own name (the last path segment, with a folder mark and the full path in its tooltip),
and the Providers control: the selected provider with its lowest remaining percentage, or
`No provider`, whose tooltip names the provider's model and which opens the Providers dialog.
The right group states the running lane count, the issues worker state with a state dot, the
watchdog's last action and age, the OS notifications control, and the running and second
version; each metric carries a 10px uppercase label so its meaning never rests on color. On a
source checkout the second value is labeled `source` and names the source version a restart
would load, or the newest fully published release on a launcher published-worktree dashboard; on
an installed host it is labeled `installed` and names the binary and manifest beside the running
one. `running` is always the version the process actually loaded, so the two differ, and `stale`
is true, only while a restart would load different code. A `latest` entry
(`status-version-drift`) renders whenever the newest published release differs from `running`, so a
dashboard behind the newest release never reads as current. The reload control
(`reload-devboard`) appears only when a replacement could not start; its accessible name and
title name both versions, and clicking it retries the same launcher. A successful replacement
needs no click and reloads every connected page once.
A mode states its status in its sidebar and workspace, never a second time in the status bar,
except the issues worker, which is detached from every dashboard and reports through
`issues-indicator`. The theme toggle and the notification indicator live in the mode rail's
action group, not the status bar.

### Verifying the interface

The client is built with `bun run build`, which also embeds the bundle into
`crates/devboard/assets` for the binary to serve from memory; `bun scripts/embed-client.mjs`
refreshes that copy on its own. Start a private dashboard with
`cargo run -p devboard -- serve --port <free> --state-dir <dir> --repo-dir <dir>` and open it in
a browser; the corpus tests cover the protocol and HTTP behavior the page depends on.

### Developing the client

The dashboard binary serves the embedded client and owns the REST API, so no dev server runs
during normal use. For client work with Vite HMR, start the server first, then Vite in another
shell:

```bash
cd .devboard
cargo run -p devboard -- serve   # backend, http://127.0.0.1:8080 by default
bun run dev                      # client with HMR, http://127.0.0.1:5173 by default
```

Vite proxies the REST roots (`/records`, `/goal`, `/issues`, `/agents`, `/flows`,
`/codebases`, `/inquiries`, `/providers`, `/resources`, `/skills`, `/versions`, `/reports`,
`/goal-proposals`, and `/agent-runs`) to `DEVBOARD_BACKEND` (default
`http://127.0.0.1:8080`). Set it to the server's address when the backend runs elsewhere, for
example `DEVBOARD_BACKEND=http://127.0.0.1:9000 bun run dev`. The mutating entries come from
`lib/endpoints.ts` and the read roots from `client/lib/rest-map.ts`, which the client and the
server read too, so the three cannot disagree about a path. A dev page whose proxy misses a root
logs the REST refusal and reloads once, exactly like a stale bundle.

The backend serves its page and every REST route without a credential. Open
`http://127.0.0.1:8080/` once in the same browser profile before loading the dev page; the Vite
proxy forwards every request and the page connects directly. The one WebSocket, a live run's
`/agent-runs/<id>/output`, is forwarded by the same root entry.

The dev server ignores the generated trees (`.tmp`, `.test-tmp`, `dist`, `coverage`). A busy
checkout writes hundreds of thousands of files under `.tmp`; watching them reloads the page for
every agent write and eventually exhausts the dev server's heap.

## Stack

- Backend: one Rust binary (Tokio and Axum) serving the embedded client, the REST API at root
  paths, and one output socket per live ACP run. Each run spawns one `omp acp` subprocess over
  stdio; no Node, Bun, or npm is needed at runtime.
- Client: Svelte 5 built with Vite, with shadcn-svelte components and its Tailwind CSS 4 setup,
  Bits UI dialogs, tooltips, and popovers, PaneForge split panes, TanStack Table data grids,
  xterm.js, and Lucide icons. All workers and assets are bundled locally; the
  page makes no network request beyond its REST polling and a live run's output socket.
- Density: 13 px body text with 12 px tables and monospace paths, code, diffs, terminals, and IDs.
- Records: read from `adrs/` through adrkit on every `GET /records` poll and after every run, so
  files added, removed, or resolved while the server runs appear without a restart. Only records
  adrkit accepts are listed. Each record carries the first paragraph of its `Decision` section as
  a short summary.
- State: the dashboard's server-owned state is written atomically to
  `<stateDir>/state/<24-hex hash of the resolved REPO_DIR>.json` (default `stateDir` is
  `<REPO_DIR>/.devboard/.tmp`, the host prefix rather than the replaceable package tree), so it
  survives a backend restart without leaking between repositories that share one harness install.
  See [Durable state](#durable-state).

> The TypeScript runtime and its `verify:*` scripts no longer exist. Where this document
> describes one of those scripts, it describes the behavior that the Rust test suite and the
> contract corpus under `contract/` now prove; run `bun run test` and
> `cargo test -p devboard-contract`.

## Install

The harness ships as native binaries built by cargo-dist. GitHub Releases is the public install,
update, and doctor surface: it carries Linux x64 and arm64 for both gnu and musl, macOS x64 and
arm64, the shell installer, the checksums, and a `devboard-manifest.json`. The Release Train
builds those artifacts from the canonical tagged Gitea commit. Gitea is the local forge and the
publishing authority — where version control, CI, and release metadata happen — and is never a
consumer dependency: a host with no Gitea installs, updates, and passes doctor from the public
GitHub release alone. Nothing publishes or reads an npm package.

A clean machine installs the harness with the released one-command installer:

```bash
curl -LsSf https://github.com/dsdenes/devboard/releases/latest/download/devboard-installer.sh | sh
devboard --version
devboard install <host>    # write the managed wrappers, skills, AGENTS.md, and .gitignore lines
devboard doctor <host>     # exit 0 when every managed file matches the released artifact
```

`devboard install [host] [--port N] [--force]` writes real files — `<host>/.omp/commands`,
`<host>/.omp/extensions`, `<host>/.omp/skills/devboard-*`, `<host>/.devboard/prompts`,
`<host>/.devboard/devboard.json`, `<host>/AGENTS.md`, and one `/.omp/skills/devboard-<name>` line
per shipped skill — and never a symlink. `--host <path>` is a synonym for the positional host.
A rerun writes no byte. It overwrites a changed package wrapper, prompt, `mcp.json`, or skill; it
deletes an untracked file the package no longer ships, including a renamed command; and it
preserves a file the host tracks in git byte-for-byte and reports it as drift. An unmarked host
skill is never read, rewritten, or deleted.

With `--port N` the install also starts exactly one dashboard on `N`, replacing any previous
dashboard for that host; without `--port` it installs only and prints the `devboard serve`
command. `devboard update [host] [--port N]` installs the newest release without a browser click
and leaves one dashboard serving.

`devboard doctor [host]` compares every managed file byte-for-byte, checks release access, the
installed version and staleness, the running dashboard's pid and port, the `.devboard` and `.omp`
layout, and the last update failure; it exits nonzero and names the failing check, while an
`AGENTS.md` differing from the template or a git-tracked payload file is reported as drift
without failing the check. The journal keeps that failure until an explicit `update-ok` record
clears it — an install that wrote a version beside the process, or an upgrade the process started
on. The informational `update` notes a host sync journals, such as an `AGENTS.md` drift line,
never clear it: a host whose install failed reads `update: …` until an update really completes.

On a host that carries a harness of its own — a source checkout's `.devboard/Cargo.toml`, an
installed `.devboard/bin/devboard`, or a built `target/release|debug/devboard` — doctor also runs
the managed `mcpServers.devboard` registration once, with the host root as its working directory,
a null stdin, and a ten-second deadline. A registration that exits nonzero, or outlives the
deadline, fails the check with `.omp/mcp.json` and the probe's first stderr line, so an
unresolvable registration can never pass. A plain installed payload carries only
`.devboard/devboard.json` and reaches its harness through `PATH`; it proves nothing about the
registration and is not probed.

### Updates

Every installed dashboard reads the public GitHub release manifest —
`/releases/latest/download/devboard-manifest.json` — at startup and every 60 seconds, downloads the
artifact for its platform, verifies the manifest's SHA-256, installs it beside the running binary,
and replaces the process without an operator click. It reads the Gitea manifest instead when
`DEVBOARD_GITEA_URL` names a Gitea instance, so a private or Gitea-only deployment still updates.
Every connected page receives the replacement event, waits for the new process, and reloads
once. An unreachable, invalid, or
mismatched manifest leaves the running process serving and is journaled once per attempt. The
`DEVBOARD_UPDATE_INTERVAL_MS` and `DEVBOARD_UPDATE_BACKOFF_MAX_MS` variables tune the cadence and
the backoff ceiling; `DEVBOARD_GITEA_URL` names an optional Gitea instance and `GITEA_TOKEN` its
token. Without either, the public GitHub read needs no credential. A
credential Gitea refuses is dropped for that read: the release metadata of a public repository
needs none, so a token the forge has since rotated away — still exported to a dashboard that
started before the rotation — cannot fail the check, because the read is retried without the
header. A repository that really needs the credential answers 401 again, and that refusal is
journaled like any other failed check.

`versionState` reports `running`, `installed`, `latest`, `stale`, and `source`. `installed` is the
version a restart would load — the manifest beside the running binary on an installed host, the
checkout's released source version on a source checkout, and the newest fully published release a
launcher restart would load on a launcher published-worktree dashboard. The process resolves it
once, when it starts, so a polled `getVersion` read answers without reading a manifest or spawning
git; an install that lands beside the process records its version in that frame, which is what a
failed replacement names. The status bar labels that value `installed` or `source` accordingly and
renders a `latest` entry whenever the newest published release differs from `running`; the reload
control appears only when a replacement could not start.

A launcher published-worktree dashboard — one the launcher starts from
`<repo>/.devboard/published/<version>/.devboard` — is a source deployment that upgrades itself.
It reads the same release manifest, verifies the newest fully published release's platform
artifact, installs the binary at `<repo>/.devboard/published/.releases/<version>/devboard`, and
replaces its own process through the ordinary handoff. It never creates
`<repo>/.devboard/bin/devboard` and never writes inside a tag worktree, so the launcher's clean
checkout stays clean. Its `installed` and `latest` name the newest fully published release and
`stale` is true while `running` is older. The release that introduces the path activates it once:
`devboard publish` hands a restart to `desktop/devboard-launcher.py`, which waits for the run's
`result.json` and then replaces the dashboard with the release publish just proved. The attempt is
recorded once per published version in `STATE_DIR/desktop/published-bootstrap.json`, the launcher
records success there, and a failed bootstrap leaves the old dashboard serving and never fails the
release.

### Landing a branch

`devboard land <branch> [--repo-dir <dir>] [--state-dir <dir>] [--json]` is the one command that
lands a worktree branch into the integration checkout and proves it. It resolves that checkout from
any directory inside the repository — a linked worktree included — so a run names only its branch,
and it needs no `cd` prefix and no host path. Its output names the merged commit, the verified
remote tip, and the checkout's divergence:

```
landed issue-1944 into main
merged 66b60d92…
remote origin/main 66b60d92… verified
ahead 0 behind 0
```

The command fetches the integration branch's upstream with `--prune`. It fast-forwards the checkout
to that tip when the checkout is behind, rebases the checkout onto it when the checkout itself
carries unpublished commits, rebases the named branch onto the integration tip inside the branch's
own worktree when its base advanced — reported as `rebased <branch> onto <integration>` — and merges
the branch with `--ff-only`, never writing a merge commit. It then pushes the integration branch,
reads the remote tip back with `git ls-remote`, and exits nonzero when that tip does not name the
merged commit. `ahead` and `behind` are the checkout's own divergence after the push. It records
the landed commit as the integrated tip under `--state-dir <dir>`, `STATE_DIR`, or
`<repository>/.devboard/.tmp`, so a later Deploy on main run can follow it; a record that cannot be
written fails the command and names that directory, because the advance would otherwise be silent.

A concurrent landing in the same shared checkout makes the ref update fail with `cannot lock ref
'HEAD'`; the command retries it with doubling, capped backoff, six attempts at most, and reports the
commit that won, so no operator reruns the merge by hand. A rejected push re-fetches the new tip,
integrates it, and retries, three attempts at most. A checkout with an unfinished merge, rebase,
cherry-pick, or revert is refused before anything moves. Uncommitted work in a path the branch
itself changes is published without touching it: the branch is rebased in its own worktree, or in a
private worktree inside the checkout's git directory when it has none, pushed from there, and the
checkout's worktree, index, and `HEAD` stay byte-identical, so a shared dirty checkout never blocks
a landing and no uncommitted work is discarded. An uncommitted path the branch does not touch is
preserved by the ordinary fast-forward, so another worker's scratch edit never blocks a landing.
A rebase that does not apply cleanly is aborted and its conflict paths are named, so the caller
finishes that rebase in the branch's worktree and calls the command again. `--json` prints the same
record as one object, and `--repo-dir` names the directory the checkout is resolved from when the
caller is not standing inside the repository.

The `devboard_land` session tool is the same landing through the MCP server: it takes only
`{ branch }`, resolves the checkout from the server's own `REPO_DIR`, and returns
`{ ok, mergedCommit, remoteTip, ahead, behind, detail }`. It calls `land.rs` rather than a second
landing path, and a refused landing answers the land path's first stderr line as the tool error.

### Release suite

`devboard publish` runs the workspace suite before it tags, pushes, or dispatches the release
workflow, and refuses the release while the suite exits nonzero. The same step runs alone as
`devboard release-suite [--dir <workspace>]`, defaulting to the harness workspace. It retries the
whole suite up to nine times and stops at the first attempt with no failing test; a test that
fails three consecutive attempts is skipped for the rest of that run, and the remaining attempts
run only the other test names through `cargo test --exact`. No tracked file is rewritten, so
`git status --porcelain` is empty afterwards and the tree is byte-identical.

Each skipped test files one Gitea issue whose title names the exact test and whose body names the
file, the failed attempt output, the released commit, and the workflow run; a later run comments on
the open issue instead of filing a second one. Filing failure prints one line and never changes the
exit code. A suite that cannot compile, or whose output names no test, is structural: it exits
nonzero, files nothing, and prints the first concrete error line. A run that quarantined every test
name is structural too, because its next attempt would execute nothing: it exits nonzero with
`every test was quarantined; nothing ran`, and the quarantine issues it collected are still filed
so the operator sees the host condition that took the suite. A build that could not write its
artifacts because the host filesystem is full is structural too, and its reason starts with
`the host filesystem is full:` and quotes that write failure, never a compile error: no repository
change frees the disk, and the release is refused until space is available. Every attempt builds
with `TMPDIR`, `TMP`, and `TEMP` naming a per-run directory under the workspace's `target/tmp`, so
the compiler temporaries `cargo`, `rustc`, and a build script's C compiler write stay on the disk
the build already uses instead of the host temporary directory, and the run removes that directory
when the suite ends. An attempt whose test binary the kernel refused to start is the one retried
case: another build writing the same target directory leaves that binary without its executable
bit, so the attempt ran no test at all. The run retries the whole suite and reports the condition
only once the attempt budget is spent, with the binary path and the errno.

### Publish-only source refresh

A canonical source checkout — one that is not a launcher published-worktree dashboard — never
installs a released binary and never replaces itself on an update check. One successful
`cargo run -p devboard -- publish` from `.devboard` is the only authorization for that dashboard to
replace itself with the published revision. `publish` writes
the request only after its fast-forward, client build, cargo-dist workflow wait, GitHub-asset
check, and Gitea-manifest check have all passed; a failed or partial publish writes no request.

A request is one JSON file, `<STATE_DIR>/source-refresh/request.json`, written atomically for each
live dashboard discovered through the shared process inventory — its `serve` command line names
the repository, port, and state directory even when no `REPO_DIR`, `PORT`, or `STATE_DIR` reaches
its environment — whose serving harness is that checkout's `.devboard`. A dashboard serving the
same repository through a published release worktree such as
`<repo>/.devboard/published/vX/.devboard` is reported as skipped and written nothing: it upgrades
itself from the release manifest, and a verification fixture without `DEVBOARD_WATCHDOG_FIXTURE=1`
is ignored. The request carries the published commit, the released version, and a deterministic
SHA-256 of the built `.devboard/dist` tree. The dashboard re-reads it on a fixed interval and
verifies that the running binary's embedded client digests identically; it never runs a second
build. A matching request replaces the process through the ordinary replacement handoff: the
replacement starts a loopback readiness listener of its own and writes a marker naming it, the old
process stops only once that listener answers the authenticated probe with the replacement's pid,
every connected page
receives `serverRestarting` and reloads once, and the applied commit is recorded in
`<STATE_DIR>/source-refresh/applied.json` so re-delivering the same publish never restarts again.
The replacement cannot answer on the dashboard port before the old process exits, which is why it
proves readiness on its own listener. It writes that marker as soon as it can answer, before the
process-table scan of its startup reaping pass: the scan can outlast a caller's readiness deadline
on a busy host, and it never proves anything about the handoff.

The interval is 60,000 ms and is configurable with `DEVBOARD_SOURCE_REFRESH_INTERVAL_MS`; values
below 1,000 ms are raised to 1,000 ms. An invalid or unreadable request, a failed replacement
spawn, or a replacement that never becomes ready leaves the old process serving on the original
port and journals the failure once per attempt. A request whose digest names a bundle other than
the one being served was superseded by a later build: it can never apply, so it is recorded once
per request as `activity` — not an update error — and the poll keeps checking, so a bundle rebuilt
back to the requested tree still applies it. A new commit, a new release tag, a rebuilt `dist`, an
edited source file, a page reload, and an update check never restart a source dashboard; only a
valid publish request or the retry of one does. Installed hosts never receive or act on a
source-refresh request.

`devboard install --host <path>` targets another repository. `DEVBOARD_RELEASE_URL` points the
updater and `devboard update` at a local manifest and artifact directory for offline verification
and CI fixtures. When the manifest's GitHub asset cannot serve the artifact and
`DEVBOARD_GITEA_URL` is set, the updater reads the same version's Gitea artifact and verifies its
checksum.

`install.sh` copies the agent wrappers under `omp/` into an existing host:

```bash
./install.sh /path/to/host
./install.sh --force /path/to/host
```

The host must already contain a `.devboard/` directory. Every file under `omp/` is copied to the
same relative path under `<host>/.omp/`; matching files are left alone, unrelated host files are
never removed, and a differing file stops the run unless `--force` is given. Skills under
`omp/skills/devboard-*` are the exception described under [Skills](#skills), and the script adds
their `/.omp/skills/devboard-<name>` lines to the host `.gitignore`, adding nothing on a rerun.

## Skills

The package ships four project-scoped skills, canonical under `.devboard/omp/skills/` and
installed on every install and update into `<host>/.omp/skills/<name>/` as real files:

|Skill|Carries|
|---|---|
|`devboard-ui-ux`|The gate-first UI/UX workflow: preflight, user journeys, significance, A2UI wireframes, OpenUI and Storybook, DESIGN.md/DTCG, and browser validation, with its four references and `scripts/preflight.sh`.|
|`devboard-restful-api-implementation`|Zalando's RESTful API Guidelines as directives plus `references/zalando-rest-rules.md`; the API Standards worker's normative source.|
|`devboard-single-responsibility-principle`|The single-responsibility policy for deciding where behavior belongs, with the five violation categories; the Single Responsibility worker's normative source.|
|`devboard-consistent-naming`|The consistent-naming policy: one concept, one name, one meaning within a bounded context, naming as a property of the conceptual model, and a published UbiLang glossary as the authoritative vocabulary whose conflicts are reported rather than renamed into a synonym.|

Each shipped `SKILL.md` carries `metadata.devboard-builtin: "true"` in its frontmatter. The
Devboard mode's Skills page renders that marker as a visible `Managed` label and never renders a
delete control for the row. Only a prepare-family skill directory — one the `/prepare-skills`
command created with `metadata.devboard-managed: "true"` — is deletable, so a built-in skill can
never be removed from the table.

A plain `omp` session started at the host root discovers them at project scope; `omp skill list`
prints one line per skill. `.devboard/install.sh`, `install`, `update`, and the automatic
replacement path all write the same bytes, marker included.

The name prefix is the ownership marker, and the marked namespace is reserved for the package:

- The package wins a `devboard-*` name. A differing file is restored to package bytes without
  `--force`, an extra file inside a shipped marked directory is removed, a marked directory the
  package no longer ships is deleted, and a marked symlink or file is replaced with a real
  directory without writing its target.
- Every unmarked skill belongs to the host. A hand-authored `house-style`, a prepare-family
  skill, or a Discover-family skill keeps its exact bytes and is never deleted by install, update,
  or prune; a host that wants a skill of its own uses an unmarked name.

`install` adds exactly one `/.omp/skills/devboard-<name>` line per shipped skill to the host
`.gitignore` and adds nothing on a rerun. The four entries are `/.omp/skills/devboard-ui-ux`,
`/.omp/skills/devboard-restful-api-implementation`,
`/.omp/skills/devboard-single-responsibility-principle`, and
`/.omp/skills/devboard-consistent-naming`. `doctor` and the update verification
compare each shipped skill directory with the installed package and exit nonzero when one byte
differs; an unmarked host skill is never inspected and never fails the check.

The global `/setup-devboard` command runs the launcher against the invoking session's working
directory. It lives here as `omp/commands/setup-devboard.md` and is linked into the user-level
command directory (`$HOME/.omp/agent/commands/setup-devboard.md`) so every session sees it.

### Providers and model selection

Provider authentication is a harness capability, not host settings. Exactly two providers exist:

|Provider|Environment variable|Model|
|---|---|---|
|OpenCode Go|`OPENCODE_API_KEY`|`opencode-go/deepseek-v4.1-flash`|
|OpenRouter|`OPENROUTER_API_KEY`|`openrouter/deepseek/deepseek-v4.1-flash-1017`|

The operator registers keys in the **Providers** dialog, reachable from the status bar's
`providers-indicator` control and the `settings.providers` palette command. The dialog supports
add, edit, enable/disable, delete with confirmation, refresh, and save. The provider control names
the model that provider pins, every saved subscription row names its model, and choosing a
provider therefore chooses its model. It shows each key's masked value, status (`ok`, `near
limit`, `exhausted`, `invalid`, `unknown`), every quota window's remaining fraction, and the last
check time. A running peer keeps the key it started with; the next peer resolves the selection
again. A key the provider itself refuses is answered by the dialog alone: the save is rejected,
the typed key is kept for a retry, and no notification is raised or issue filed, because the
operator owns that fix. Every other provider change failure keeps the error notification that
surfaces a harness or stored-state fault.

Credentials live in `<stateDir>/providers/credentials.json` and the same-directory backup
`<stateDir>/providers/credentials.backup.json` (directory `0700`, both files `0600`, atomic
replacement). Every save writes both from the same envelope and the same subscriptions, and the
two files are byte-identical after a successful mutation; a mutation whose write fails changes
neither file and is not adopted. A file whose envelope is unusable is moved aside, and a file with
only some unusable entries is copied to `credentials.json.damaged-<timestamp>-<random>` before the
loadable entries are rewritten, so the original bytes stay recoverable.

Every reader prefers the primary and falls back to the backup, so a valid backup is never reported
as an empty store. At startup and on every existing 60-second provider refresh, before any provider
state or selection snapshot is published, the dashboard restores a missing or unusable primary from
the backup or from its non-empty in-memory list; deleting both files in one tick restores both from
that list. A valid primary with a missing, differing, or unusable backup rewrites the backup and
journals one `activity` record, with no error frame, issue, or refusal. There is no second file
guarantee beyond these two paths: a process that holds no list and finds neither file cannot
recover key material, which is what the loss path reports.

The first detection of a missing or unusable primary is one loss event: one `server-error` journal
record naming the primary path, one app-wide `{"type":"error"}` frame naming it, and, when the
harness source checkout has `DEVBOARD_GITEA_URL` configured, exactly one issue through the Gitea
reporting path with no key material. A dashboard serving a verification fixture — a repository
under `<anything>/.devboard/.tmp` or `<anything>/.devboard/.test-tmp` — journals and broadcasts the
loss but files no issue, because the test that started it deletes the state and proves an
assertion; the watchdog never surveys such a dashboard either. Repeated detections of the same loss
add nothing, including across a restart that reads the marker; a loss ends when the primary is
valid again after repair or a successful mutation, and a later loss alarms again. The key-free
presence marker
`<stateDir>/state/provider-credentials.json`
distinguishes a lost store from a fresh one and records the loss identity and whether its alarm was
emitted. When both files are missing and no in-memory list exists, the marker makes `providersState`
and every worker `ProviderUnavailable` report lost credentials naming the primary path and
`settings.providers`, never a fresh `No provider is configured`; a directory with neither
credentials nor the marker keeps the fresh refusal. A worker that previously resolved a provider
re-reads an empty store on a bounded schedule (five pauses totalling 3.35 s, at least two attempts),
resolves if either file returns inside that window, and otherwise refuses with the precise loss.
The selection snapshot stays as evidence until a successful save. Both files, the selection
snapshot, and the marker survive a dashboard restart and are never removed by `devboard cleanup` or
the watchdog sweep, however old they are.

Generated per-peer agent directories live beside the credentials under
`<stateDir>/providers/agents/<selection-id>/`. No key is ever returned by a
command or event, written to the journal or activity log, placed in an issue, or placed in a
process's argv; the only value the interface receives is a mask ending in at most the last four
characters, and no command or HTTP route exposes the backup file. The durable state file and the
presence marker under `<stateDir>/state/` carry no key material.

Usage is read from `https://opencode.ai/zen/go/v1/usage` (`rolling`, `weekly`, and `monthly`
percent used) and `https://openrouter.ai/api/v1/key` (`limit_remaining` and `limit`).
`DEVBOARD_OPENCODE_GO_USAGE_BASE_URL` and `DEVBOARD_OPENROUTER_USAGE_BASE_URL` override the base
URLs for tests and offline verification. A key's usage is fetched at most once per 60 seconds
unless the operator forces a refresh. A `getProviders` read answers the cached report
and never waits for the usage endpoint; when it finds cached usage older than 60 seconds it wakes
the dashboard's own background task. That task refreshes a stale report and pushes a fresh
`providersState` every 60 seconds while at least one dashboard is connected, so the dialog's
usage never stays stale. With no client connected the periodic refresh makes no provider call; a
read that finds a stale report wakes it on demand. Selection never waits on this endpoint: a peer
start resolves its provider from the cached report and the background task is the only path that
replaces it, so a slow or unreachable usage endpoint delays no Start.

A detached worker outlives the credential list it was started with, so every agent it starts
resolves the provider again instead of inheriting the worker's original key. The issue worker
resolves once per issue run, Auto Scout once per scan, and Design once per cycle; a run that
started before a key was added keeps its key, and the next run uses the current selection. Every
refresh also writes `<stateDir>/providers/selection.json` with the selected provider, subscription
id, label, model, and headroom; the file carries no key material. A worker's own resolution has no
usage cache, so an equal-headroom tie follows that snapshot and the run starts on the subscription
the dashboard chose; without a snapshot it falls back to the operator's list order. The MCP
optimizer finalizer cannot probe usage at all, so it reads the snapshot and leads with the
dashboard's selected subscription, then falls back to the operator's list order when no snapshot
exists.

Remaining is `1 - percent/100` for each Go window and `limit_remaining / limit` for OpenRouter,
or unlimited when the account has no limit. A subscription is eligible only when every gating
window is strictly above **1% remaining**; that is the rule the dialog states. Eligible
OpenCode Go subscriptions rank by their lowest remaining window; a tie first follows the
subscription named in the dashboard's `selection.json`, then the operator's list order. A detached
worker has no usage cache of its own, so without that preference every Go key ties at unknown
headroom and the first stored key would serve the run regardless of what the dashboard chose. A
key whose usage check failed or timed out stays eligible with unknown headroom and ranks below
every key with known headroom. When no Go subscription is eligible, the peer starts
on the OpenRouter fallback model; when neither provider has an eligible subscription, no process
starts and the UI and event stream report the reason. With no subscription configured at all,
every peer start is refused with an error pointing at the Providers dialog, so a peer never
silently inherits the operator's OMP login.

Every agent process — goal work, lifecycle lanes, Flow, issues, Auto Scout, Design, Ask, Discover,
goal drafts, skills preparation, and the MCP optimizer finalizer — starts with
`PI_CODING_AGENT_DIR` pointing at a generated directory under `<stateDir>/providers/agents/`. Its
`config.yml` pins `default`, `plan`, `smol`, `slow`, and `task` to the selected model. A Go
selection also sets
`retry.modelFallback: true`, `retry.fallbackOn: any`, and a chain from `opencode-go/*` to the
OpenRouter fallback; an OpenRouter selection sets no chain. Every selection also names `ollama`,
`lm-studio`, `llama.cpp`, and `apple` in `disabledProviders`: OMP discovers those implicit local
model servers on every start, a peer can only run the two catalog providers, and the failed probes
would otherwise log warnings the watchdog files as evidence. The peer environment removes the
operator's inherited `OPENCODE_API_KEY` and `OPENROUTER_API_KEY` first, then adds only the
selected keys (a Go peer also receives an OpenRouter key when one exists, for its fallback
chain).

The installer writes no project-level `omp/config.yml`, because any `modelRoles` pin there would
override the per-peer selection. The interactive agent started in the repository keeps OMP's
configured default, and every generated peer directory owns its own `config.yml`.

The provider test suite proves the selection matrix, the 1% boundary, unknown-usage ranking,
OpenRouter fallback, refusal, masking, environment and argv hygiene, generated roles,
persistence, and cleanup protection against a local provider stub and a deterministic ACP peer.

## Build and run

Run the interface from this directory:

```bash
cd .devboard
bun install
bun run build
bun run check
bunx tsc --noEmit
ADRS_DIR="<host>/adrs" cargo run -p devboard -- serve
```

`bun run check` type-checks every `.svelte` and `.ts` file under `client/` and `server/`;
`bunx tsc --noEmit` type-checks the TypeScript sources.

Open `http://127.0.0.1:8080/`. The server binds to `127.0.0.1` by default.

## Decision records

`adrs/` is an adrkit corpus. Every record opens with YAML frontmatter — `schemaVersion: 0.2.0`,
`id`, `title`, `status`, `date`, `deciders`, and `affects` — and keeps its markdown body below the
closing fence. The server reads the corpus through `@adrkit/core`'s `lintCorpus`, so a `.md` file
whose frontmatter adrkit rejects never appears in the listing, in `pending`, or in `next`.

A record is pending when its frontmatter `status` is `draft` or `proposed`; every other status is
resolved. Records are ordered by file name, `next` is the first pending file in that order, and the
interface renders the status with a capital first letter.

Run the corpus tooling from `.devboard`:

```bash
bun run adr:lint     # adr lint --dir ../adrs
bun run adr:graph    # adr graph --dir ../adrs
bun run adr:queue    # adr queue --dir ../adrs
```

`.github/workflows/adr.yml` installs the harness dependencies and runs `bun run adr:lint` on every
push to `main` and every pull request. On a pull request it also runs the `mbeacom/adrkit` action
with `dir: adrs`, which comments the pull request's governing decisions.

`.devboard/omp/mcp.json` declares two stdio MCP servers. `adrkit` runs
`bunx @adrkit/mcp --cwd . --dir adrs` and answers `tools/list` with `search_decisions`,
`get_decision`, `get_decision_context`, and `list_superseded`. `devboard` runs the harness's own
server; see [Devboard MCP server](#devboard-mcp-server) for its tools, bounds, and confinement.

## Durable state

The dashboard keeps the state that drives the page in one file per host repository and restores
it from a new process after a graceful stop, a launcher restart, or a `SIGKILL`. The file is
`<stateDir>/state/<key>.json`, where `key` is the 24-hex SHA-256 prefix of the resolved
`REPO_DIR` (made absolute against the working directory and stripped of `.` and `..`
lexically; the same key every project state directory and the journal use) and `stateDir` is
the harness state directory,
`<REPO_DIR>/.devboard/.tmp` by default and overridable with `STATE_DIR`. A `STATE_DIR` inside
the repository survives an implementation reset unchanged, and the reset records its path in the
checkout's
`.git/info/exclude` so it is never staged or reported as untracked; a `STATE_DIR` equal to the
repository root is refused because preserving the state would preserve the whole checkout. Two
repositories that share one harness therefore never read or overwrite each other's lifecycle,
lane, pass, or foreground state, and a repository with no stored state starts at pass 1 with no
lanes and no
`lifecycleState` until a run starts. The file is never committed, never copied between
repositories, and never written outside the repository root.

Every change a client can observe is written before the event that announces it is broadcast.
Writes replace the file atomically (temporary file plus rename), so the last complete state stays
readable at every instant, a kill during a write leaves the previous state, and a client never
sees an event that the replacement process cannot replay. The stored state covers the lifecycle
stage, pass, work, and paused flag; every lane with its id, kind, epic or record, attempt, status,
activity, question, blocked/failure bookkeeping, and remaining retention; epic attempts,
`mainAtFailure`, status, and the parked and retrying sets; the last reported lifecycle state
including `finished`; the manual ADR sequence; goal creation; goal revision with its guidance;
skills preparation with the pre-run rollback snapshot; an interrupted implementation reset; and an
accepted `whenIdle` restart. Browser-only state (open page per mode, drafts, layout, theme,
notifications, connection status) and full ACP transcripts, raw stderr, and secrets stay out of the file.

Restored activity is bounded per foreground run and per lane at the first of 1,000 entries or
1 MiB of UTF-8 text. Within that bound no line is lost across a kill; beyond it the newest
entries are kept and one marker entry stating that earlier activity was trimmed precedes them.
The total serialized state for one repository stays under 32 MiB with 20 concurrent lanes at
full bounds.

An open epic is an issue carrying the exact `devboard:goal-mode` label, the label `/epic-next`
files and the Issues worker skips. During the label migration the tracker read also picks up an
issue carrying `epic` ignoring case or the `devboard-epic` marker, so Goal mode adopts it instead
of letting it fall between the two modes.

A restored lifecycle that was advancing re-spawns every incomplete lane with the same id, kind,
epic or record, attempt, recorded activity (as an exact prefix), and lifecycle position:
implementation lanes receive `/implement-next-epic <epic>`, a generation lane receives
`/epic-next`, and an ADR lane receives the same `agentPrompt(adrDir, file)`. The replacement
never creates a second lane for an epic that still owns one, `laneSequence` continues above the
highest restored id, a retrying epic retries after the configured backoff, and a parked epic
starts no peer until `main` advances past its recorded revision. A queued generation pass runs
exactly once after the restored in-flight pass. A run that was paused stays paused: its lanes
replay status `paused`, no stage transition, tracker read, retry, generation pass, or new peer
happens until `resumeLifecycle`, and the resume then re-spawns each interrupted lane.

Foreground work that was live at death resumes with its original input. A manual ADR sequence
continues from its persisted record, re-spawning that record only while it is still pending
and otherwise advancing to the next pending record; goal creation re-spawns `/goal-outcome`; a
revision re-spawns the same prompt including its original guidance; skills preparation re-spawns
the `/prepare-skills` prompt naming `GOAL_FILE` after restoring the same pre-run snapshot, so a
resumed preparation that ends in failure restores the exact bytes captured before the original
run. An interrupted discovery agent
re-spawns its own command against the same host, or reuses the stored remote project's saved
checkout, with its recorded activity kept as a prefix; the remaining agents of an interrupted Run
all stay idle until the operator starts that command again. Restored activity is kept and new lines
append. A pending lane or foreground question is replayed to every connecting client
after the restored activity; answering a restored question that the replacement peer has not
re-issued is refused with `The question is no longer pending.` and the page updates without a
reload. Before re-spawning a unit, the replacement ends any recorded ACP child of the killed
process whose process table entry proves it is that peer; it never signals a process it cannot
prove.

A reset that was active at death is never re-run. The replacement performs no git commit, push,
deletion, or staging, emits `implementationResetStopped` with `completed: false` and one `error`
naming the interruption, and leaves the working tree and refs as the killed process left them.
After a successful reset the stored state holds pass 1 and the idle `goal` stage, so a restart
restores neither the old lanes nor the old pass. An accepted `restartServer` with
`whenIdle: true` survives the process death and is honored exactly once after the restored work
becomes idle; the pending flag is cleared before the launcher is invoked, so the replacement
never restarts itself again for the same request. With no launcher configured, the existing
unavailable-restart error is reported and the flag is cleared.

### Detached runs and parallel workers

Every agentic run the dashboard starts owns a detached process, not a peer inside the server: the
lifecycle lanes, a manual ADR run, goal creation, goal revision, skills preparation, goal-draft
elaboration, Codebase, Flow, and Ask. Each owner spawns the ACP peer, appends activity to a
run-keyed file, publishes its question, and consumes answer, stop, pause, and resume commands.
A goal-draft owner consumes commands every 250 ms and records the id of the answer it applied in
its published state, because a peer that asks its next question at once replaces the applied run
state in the same tick. The answer reply waits for that acknowledgement, bounded at 700 ms, so it
carries the applied state without waiting out the bound; a slower owner still leaves the page's
poll as the fallback.
When a newer harness replaces the dashboard, the owners stay alive; the replacement leases and
re-attaches to the same runs, so state and activity replay after reconnect, an answer reaches the
same run, Stop ends it, and no replacement records the run as stopped or interrupted. A non-
replacement server exit ends its runs and records the interruption, because no replacement owns
them.

Each background worker family also accepts a live worker of more than one harness version. The
running version starts its own worker as soon as an older-version worker is live, sends the older
worker a `drain`, and claims every unit that arises afterwards; the older worker starts no new
unit, finishes its in-flight unit, exits when that unit ends, releases its lock, and leaves its
state, run directories, and activity readable. A worker of a version that has published no state
of its own inherits the newest published state — the file with the newest `updatedAt` among every
version's file and the legacy unversioned file — so a fresh version resumes the cadence anchor,
run id, limits, and sync the last live worker published, and a version that already has its own
file keeps it. The predecessor's drain notice is never inherited: `Draining:` and `Drained:` name
the worker that ended, never the one now starting. The mode lists every live worker with its version
and merges every running unit into one view, so no surface reports a worker/dashboard or
front-end/backend version divergence. While a newer worker takes over, the issues status bar
reports the family's running work, `issues working (N)` with N summed across every attached
worker, instead of the older member's `pausing`; the drained worker still records its own truthful
state, and the Overview's poll line keeps reporting whichever attached worker polls, so an
automatic drain is never shown as an operator Pause. Every running Overview row, Agents card, and run detail names the harness version of the worker
that owns that run: the label comes from the run record, backed by the owning worker's live lock while it is
live, never from the dashboard's own version, and the older version stays named in history after
its worker retires. Start launches the newest installed version when no worker is live; every
control a family's own page offers applies to every live worker of that family. With no worker
live, installing a newer version starts none. A worker or run started by a version that predates
this mechanism has no drain command; it is never killed mid-unit, and the dashboard's own drain
marker still distinguishes its automatic drain from a manual Pause.

The operator's Start and Stop are a durable family intent, not a report read back from a worker's
state. The dashboard records it under `<stateDir>/families/<repo-key>/<family>.json` with
`enabled` and `confirmed`: `enabled` is the last Start/Stop, and `confirmed` is proof that a worker
of that intent generation actually attached. A card reconciles from the intent and the live
processes, so a disabled family is drained and never started by a version takeover, an abandoned
Start is not retried, and a confirmed enabled family whose worker exited starts again on the
newest version. A Stop is idempotent: it records the command even when no worker is live, and a
failed intent write refuses the command rather than half-applying it. The projection is never
`stopped` while a worker or one of the family's agent peers is alive: a live worker reads
`running` (or `stopping` when its state says it is ending), a disabled family that still runs
reads `stopping`, and a live peer with no worker reads `stopping` with its pid until it is reaped.
Every ACP peer carries a kernel parent-death signal and a supervision record, so a killed worker
cannot leave an agent with working tools behind; the record is removed when the peer is reaped.

A closed or failed lane whose retention window expired while the server was down is not
replayed; the remaining window is honored after a restart. An unreadable, truncated, or
unsupported-version state file never prevents startup: the server renames it aside inside
`stateDir` (`.damaged-<timestamp>`), starts from the initial state, and reports exactly one
`error` to the first connecting client and on stderr, leaving the preserved bytes in place. A
read-only state directory never stops the server: it keeps serving from memory and reports one
`error` on stderr and in the journal.

### Process supervision

Every long-lived process the harness starts — a dashboard under verification, an ACP peer, a
detached run owner, a goal-draft owner, a background worker entry point, and a fixture peer —
starts through one helper. The child leads its own process group and is recorded before the
caller uses it, as `{pid, argv, cwd, ownerPid, startedAt, startTicks, pgid}` under
`<STATE_DIR>/supervision/<pid>.json`. `argv` and `startTicks` are read from `/proc` right after
the spawn, so a recycled pid is never mistaken for the recorded child. The record leaves when the
child exits, or with the reaping pass that ends it.

One reaper ends a child only under one of two proofs:

- The record exists, its recorded `argv` and start ticks still match the live process, and the
  recorded owner pid is dead (a zombie counts as dead). The child's whole process group is
  signalled: SIGTERM, then SIGKILL after a two-second grace, and then the record is removed.
- No record exists, the process is a fixture peer, a run owner, a goal-draft owner, or a worker
  entry point of any family or harness version, its cwd or `REPO_DIR` sits in a
  `.devboard/.tmp` scratch directory, and its ancestor chain reaches PID 1 again with no live
  harness supervisor left in it: whatever started it is gone. A live test runner, verification
  script, dashboard, or watchdog in the chain still owns the process and it is never a
  candidate; the job runner's own subreaper is not a harness supervisor, so a job's orphaned
  grandchildren stay candidates. It must also have lived five seconds, so a child whose record
  is still being written is never a candidate. A dashboard is never a candidate for this proof:
  a replacement and a verification dashboard are reparented by design, so only their own record
  can end them.

A doubt never signals. A recorded child whose owner is alive is left alone, and its record is
touched so the age-based sweep never deletes the proof. A pid that a live detached-run or
goal-draft lease or handoff names, and a pid a live worker lock of any version holds, is never
signalled. Every candidate the reaper leaves, and every kill, is appended to
`<STATE_DIR>/supervision/reaped.jsonl`.

The reaper is one implementation with two activations: the running watchdog worker reaps on its
own 30-second interval, independent of the cycle cadence, and every dashboard start reaps once
before it serves. On a platform without `/proc` the reaper reports itself unavailable and signals
nothing. Run one pass by hand from `.devboard`:

```bash
devboard worker watchdog --processes --dry-run --repo <root>   # print candidates
devboard worker watchdog --processes --once --repo <root>      # kill under the two proofs
```

A dashboard binds its port only once every startup step that can take time — the reaping pass,
the running-version read, the governor install, and the app's own restore — has finished, and it
serves immediately after the bind. The version marker and the guard record name a configured
port before the bind; a dashboard started on an ephemeral port (`--port 0`, fixtures only)
records the resolved port after it. A client that reaches the port while the dashboard starts
therefore meets a refused connection it retries, never a listener that accepts a request and
holds it until the startup completes.

One thread outside the async runtime watches a pulse the runtime must keep beating every 250 ms.
A runtime that stops scheduling — a task blocked on a lock it already holds, so no worker polls
the I/O driver — stays alive and answers nothing while its updater, workers, and pages stop with
it. When the pulse is silent past the threshold (20 s by default, `DEVBOARD_STALL_SECONDS`
overrides it in seconds; `0` disables the watchdog, values below 5 are raised to 5), the thread
appends a `server-error` journal record without taking the journal's mutex, writes
`<STATE_DIR>/stall-watchdog-report.txt` with the thread count and kernel states, and re-execs the
same program with the same arguments and environment. The listener and the frozen threads are
replaced, the durable state restores, and the dashboard serves again in place. A stall inside the
five-minute restart cooldown is not transient, so that one exits 70 and leaves the diagnosis
instead of restarting forever; the record is `<STATE_DIR>/stall-watchdog.json`.

## Flow Mode

The mode rail carries five client-only modes, `Goal`, `Issues`, `Flow`, `Codebase`, and
`Devboard` (`data-testid="mode-goal"`, `data-testid="mode-flow"`,
`data-testid="mode-discover"`, and `data-testid="mode-devboard"`). Switching is a view change
only: it sends no action request and starts, stops, pauses, or resumes no work in any mode. The
palette lists `view.mode.devboard` with `Alt+5`, and `devboard.tab.tools` opens the mode's one
page. Goal Mode is the goal, ADR, epic,
lifecycle, and skills interface described above. Flow Mode is one implementation session that the
developer steers while it works: the developer interviews for a goal, starts an implementation
agent in an isolated worktree, reviews the changes as color-coded decisions, discusses a decision
with a read-only agent, and writes steering notes the agent consumes between checkpoints; the decision
board is a read-only view of the sections the server and the implementation append.

### One mode at a time

Both modes may be viewed at any time, but only one may hold the checkout. Starting Flow work —
creating its goal, starting its implementation — is refused with one `error` while any Goal Mode
work is live; starting a Goal Mode run, lifecycle, goal creation or revision, or skills
preparation is refused with one `error` while any Flow work is live. Merging a Flow pull request
is likewise refused while Goal Mode work is live. Flow work means a goal interview, an
implementation turn, a change analysis, a decision conversation, or pull-request work. View
switching and read-only commands stay available in both cases. Goal Mode's implementation reset is
refused while a Flow session exists whose worktree or pull request is not merged.

### Commands and events

Flow Mode uses REST at `/flows`. The page polls the workspace and posts its actions:
`POST /flows/goals`, `DELETE /flows/goals`, `POST /flows/implementations`,
`DELETE /flows/implementations`, `POST /flows/pull-request-retries`, `PATCH /flows/pull-requests`,
`POST /flows/pull-request-merges`, `POST /flows/steering`, `PATCH /flows/decisions/{id}`,
`POST /flows/decision-refusals`, `POST /flows/decision-opens`, `DELETE /flows/decision-opens`,
`POST /flows/conversations/messages`, `POST /flows/conclusions`, `DELETE /flows/blockers/{id}`, and
`POST /flows/answers` (with `target` naming the goal, implementation, or conversation question).
`PATCH /flows/decisions/{id}` requires an `accepted` boolean in the body and refuses its absence or
any other JSON type with a 400.
The workspace representation carries `flowSnapshot`, `flowGoalStarted`, `flowGoalStopped`,
`flowImplementationStarted`, `flowStopped`, `flowActivity`, `flowQuestion`, `flowFiles`,
`flowDecisions`, `flowSteering`, `flowDecisions`, `flowCheckpoints`, `flowVerification`,
`flowBlockers`, `flowPr`, `flowPrs`, `flowNotice`, `flowError`, `flowConversationStarted`,
`flowConversationActivity`, `flowConversationQuestion`, `flowConversationMessage`, and
`flowConversationStopped`. A page load with a Flow session receives one `flowSnapshot` holding the
whole state, so a reload never loses a decision, checkpoint, verification result, blocker, steering
note, decision board, or pull-request state. The snapshot also carries `prs`, the ordered
pull-request list bottom to top, and `skills`, the loadable skill names the Overview's skills
drop-down lists from the same scan and `skills.ignoredSkills` exclusions the installed-skills page
uses. Flow's Implementation surface is Overview: stage 1 is the goal widget, stage 2 is the run
view with the skills drop-down above the stream, and stage 3 replaces the stream with merge
readiness rows, CI badges, and one Merge control per request. On a GitHub origin the
implementation agent creates stacked draft pull requests with `gh stack` and records each through
`flow_pr_record`; the server creates one request only on every other forge. While a stored session is still being restored, the
same read answers one `flowSnapshot` whose `status` is `restoring` instead of the empty
representation, so a restore in progress is never reported as no Flow work; a server that holds no
Flow session answers an empty representation and the view starts empty.

Flow's four agent commands are `/flow-goal <session-dir>`, `/flow-implement <session-dir>`,
`/flow-change <session-dir>`, and `/flow-decision <session-dir> <decision-id>`. The server spawns each
as its own ACP peer; the goal interview runs in the repository root, the implementation runs with
the isolated worktree as its working directory, and the change analyst and decision conversation are
read-only.

### Goal and implementation

`createFlowGoal` creates a session when none is unmerged and starts `/flow-goal <session-dir>` in
one ACP peer. The prompt interviews the developer one question at a time until the desired end
result and every load-bearing boundary are settled, then writes only `<session-dir>/goal.md`; its
questions arrive as `flowQuestion` with `target: "goal"` and are answered with `flowAnswer`. The
goal text is end-result only: no implementation, technology, path, step, or internal criterion.
An interview has no wall-clock bound: it runs until the agent finishes, the agent fails, or the
operator cancels it. `<session-dir>/goal.md` is removed before each interview, so only a file that
interview writes can be accepted. Any interview is cancellable while its agent works or a question
waits: the Goal interview panel carries one `Cancel goal interview` control that sends
`cancelFlowGoal`; the control is absent when no interview is active. Cancel closes the interview
peer and reports `flowGoalStopped` with `completed: false`, never a `flowError`: the accepted
`goal.md`, the session goal, and the read-only goal return byte for byte, and a session or scratch
directory opened only for that Create is removed. A failed turn reports one `flowError` and
`flowGoalStopped` with `completed: false`, and leaves the previous accepted goal unchanged.
`startFlowImplementation` requires a non-empty goal and starts `/flow-implement`; `stopFlowImplementation` ends that peer and
reports the session `stopped`. A session whose pull request has merged cannot be restarted: create
a new goal.

The implementation commits each coherent unit itself, records the unit's verification through
`flow_verification_record`, and appends one checkpoint through `flow_checkpoint_record`. On a
GitHub origin it creates stacked draft pull requests with `gh stack`, records each through
`flow_pr_record`, and pushes only those branches; on every other forge it pushes nothing and the
server owns the one request. Each checkpoint is one commit, and the view labels it a commit: the sidebar's Commits
group shows its short sha and the verification result the agent recorded for it. The server reads
its commits, reconciles the recorded checkpoints, follows the diff, and runs the change analyst
whenever the diff changes. A recorded checkpoint is authoritative for its commit: when the watcher
projected that commit before the record arrived, the next pass replaces the projected summary,
file count, verdict, and check with the recorded values. The developer watches activity, answers
implementation questions, accepts or refuses decisions, and writes steering notes and decisions
while it works. A refused decision becomes a steering note telling the agent to abandon that change
and implement another solution.

### Session state

A session lives at `<stateDir>/flow/<24-hex repoKey(REPO_DIR)>/<session-id>/`, keyed exactly
like the dashboard state, so repositories sharing one harness never see each other's sessions.
`stateDir` is the harness state directory (`<REPO_DIR>/.devboard/.tmp` by default, overridable with
`STATE_DIR`); `<session-id>` is an 8-hex id chosen when the session is created. The directory is
never committed and never written into the host.

|File|Contents|
|---|---|
|`goal.md`|The goal text `/flow-goal` wrote.|
|`decision-board.md`|The decision board: appended timestamped sections.|
|`steering.jsonl`|Append-only developer steering notes.|
|`steering-ack.jsonl`|The ids of steering notes the implementation acknowledged through `flow_steering_ack`.|
|`checkpoints.jsonl`|One JSON line per commit recorded through `flow_checkpoint_record`: id, time, summary, files, sha, verification, command, output. The command and output are the local check the agent recorded immediately before the checkpoint.|
|`verification.json`|Latest result recorded through `flow_verification_record`: command, status, timestamp, output.|
|`changes.json`|The current changed files with status, insertion and deletion counts, and diffs.|
|`accepted.json`|The decision signatures the developer accepted.|
|`blockers.jsonl`|One JSON line per distinct `DEVBOARD-BLOCKED:` marker text an implementation printed.|
|`pull-requests.jsonl`|One JSON line per request the implementation recorded through `flow_pr_record`: number, url, title, forge, state, head, base. The server holds the ordered list and reads each row's readiness from the forge.|
|`session.json`|Machine state: ids, status, worktree, branch, base, decision board, decisions, checkpoints, PR. A checkpoint also carries the forge's `commitUrl` and `checksUrl` once the branch is pushed, and `ciUrl` when the forge reports a CI run for that commit; with no reported run the checks page is the verification link.|
|`request.json`|Analyst input: goal, decision board, changed files and diffs, previous decisions.|
|`decisions.json`|The reconciled decision list: each decision's id, category, concept, description, files, and acceptance. The change analyst registers the raw list through `flow_decisions_register`; the server rewrites the file with the list it publishes.|

`goal.md`, `decision-board.md`, `verification.json`, and `checkpoints.jsonl` are re-read on restore,
so text a developer or agent changed while the server was down is the text the replacement uses.
`session.json` is the source of truth for status, worktree, branch, the decision board, decisions,
accepted signatures, changed files, blockers, and the pull request.

### Decisions

The change analyst groups every changed file into one or more concept decisions and registers the
complete list through the Devboard MCP `flow_decisions_register` tool, which writes `decisions.json`.
The prompt describes the complete classification and the tool returns the recorded path and count;
no answer file is requested or parsed. A decision is one concept, not one changed file: every file
that expresses the concept is listed in that decision, and a file appears in more than one decision
only when distinct concepts genuinely touch it. Each decision has a fixed category, a concept naming
the behavior at stake, one minimal description, and the files it covers. The description is the
whole decision: one line, one sentence, at most 120 characters and 15 words, naming the concept and
the choice it asks for, with no elaboration (`because`, `so that`, `in order to`, `which`, `while`,
`to avoid`) and no file path, code identifier, or diff statistic. The server validates each entry: a
malformed one is dropped alone while every valid concept decision keeps its complete file set, and
every file no valid decision names is covered by one `structure` decision named `Unclassified
changes`, never one decision per file. A failed, timed-out, empty, or wholly invalid analyst list
leaves that same one decision beside a notice naming the classification failure. A stored session
whose decision list is the retired per-file fallback is re-analyzed once on restore, without an
operator Start, and the board shows the classifying notice until that answer arrives. The seven
categories are:

- `contract` — an interface another part of the system or an external caller depends on.
- `entity` — the identity, lifecycle, or ownership of a domain object.
- `naming` — a rename or terminology change with behavior otherwise unchanged.
- `data` — a migration, schema, persistence, or stored-data shape change.
- `dependency` — an added, removed, or changed external package, service, or tool.
- `irreversible` — a change that is costly or impossible to undo after shipping.
- `structure` — file layout, module boundaries, or code organization, and the fallback for a
  change no clearer category explains.

Every category has its own color token, each with a light and a dark variant:
`--flow-contract` and `--flow-contract-surface` through
`--flow-structure` and `--flow-structure-surface`, defined for the day theme in `:root` and
overridden in the dark theme. A decision carries `data-category="<category>"` and always renders its
category label as text, so the color is never the only signal.

A decision's id is a signature: the first 16 hex characters of a SHA-256 over its category, its
sorted file paths, and those files' normalized diffs. The concept and description are display
metadata and never part of it. Acceptance is keyed by that signature and persisted in
`accepted.json`; a re-analysis that finds the same category, files, and diff keeps the same
signature and therefore stays accepted, while any edit to those files yields a new signature and
an unaccepted decision. A decision whose files leave the diff disappears, and its stale signature is
dropped from `accepted.json`. Every file left unnamed by the analyst is still shown, as a
`structure` decision, so no changed file is ever hidden.

### Steering and the decision board

`sendFlowSteering` appends a timestamped note to `steering.jsonl`; the feed is append-only and
never rewritten. Notes carry `new` until the implementation calls the Devboard MCP
`flow_steering_ack` tool with the consumed ids, after which the server reports them `read`. The
implementation reads only the lines it has not consumed, acknowledges the ids it acted on, and
applies every direction before its next checkpoint; the tool appends each id once and returns the
ids it wrote and skipped. Refusing a decision records the refusal as a steering note, and concluding
a decision conversation appends its conclusion to the decision board and adds one steering note.

A merged session accepts no steering note: its tick returns before any acknowledgement, so
`sendFlowSteering` answers a `flowError` naming the session and appends nothing. A `stopped`
session still accepts a note, because a restarted implementation reads it at its next checkpoint;
the panel and the `flow.steering.send` command disable the send only while `status` is `merged`.

The decision board is `<session-dir>/decision-board.md`, rendered read-only in the UI. Sections the
server appends — a decision conclusion, for example — are timestamped and source-named, and only
ever append: they never edit, reflow, or remove an earlier section. An appended section is a
record, not a vote, and the implementation must not rewrite the board.

### Worktree, pull request, and merge

Starting an implementation creates the worktree `<repo>/.worktree/flow-<session-id>` on branch
`flow/<session-id>`, based on `origin/main` when it exists and on `main` otherwise, and runs
`/flow-implement <session-dir>` with that worktree as its working directory. The agent works and
commits only there; the server watches the branch and records every checkpoint it finds.

The first checkpoint beyond the base revision makes the server push the branch and open one draft
pull request or merge request against `main`, using the forge named by `origin`; later checkpoints
update its title and body with the goal and the decision board. The developer marks it ready
manually, only after the implementation is stopped and the worktree is clean. The developer then
merges it manually through the forge, and only as a merge commit — never squash, never rebase, and
only after both modes' work has stopped and the worktree is clean. Flow never merges on a
schedule, never force-pushes, and never rewrites the branch.

Every `git`, `gh`, and `glab` child Flow starts carries the `commandTimeoutMs` bound (60 s by
default), and the forge's credential probe is bounded by the same value. A command that outlives
it is killed and reported as a failed push or forge call: the failure is persisted in `prError`,
the pull-request busy flag is cleared, and a later checkpoint or `retryFlowPr` can sync again
without restarting the server.

After a successful merge the server fast-forwards the host's `main` checkout when it is on `main`
and clean, removes the worktree, and deletes the local and remote branch once the branch tip is an
ancestor of `origin/main`. Whatever it could not remove is reported as a leftover and as one
`error`; the session still records the merge, and the leftover names each path or ref so nothing is
silently abandoned. A cleanup that leaves anything keeps the retry armed: the next server start
runs it again until the worktree and both branches are gone. A failed `git fetch origin` is its own
leftover, so the ancestry check is skipped rather than judging the branch against a stale
`origin/main`.

### Restart and resume

A graceful stop, launcher restart, or `SIGKILL` leaves the session on disk. The replacement reads
the session directory and re-emits its complete state. A session that was running is reported
`stopped`, its pending question is cleared, and the server sends one `flowNotice` saying the Flow
implementation stopped and that starting it again resumes it. The durable child ledger includes
Flow's own peers: a live implementation (recorded with its worktree as the working directory), goal
interview, change analyst, and decision conversation are written to the state file, so the
replacement proves and ends each one before anything can start another implementation in the same
worktree. It never re-spawns a Flow agent on its own: no goal interview, implementation turn,
change analysis, or decision conversation resumes automatically. Selecting `Start implementation`
re-spawns `/flow-implement` with the same session
directory, and the agent reads the persisted goal, decision board, decisions, steering acks, checkpoints,
and verification before continuing. A session that was idle stays idle. The replacement recomputes the
diff and decisions from the worktree without spawning an analyst, so a restart can never lose review
state or overwrite a newer decision list.

### What Flow never does

Flow never creates an issue or an epic, never queries the tracker, and never labels, closes, or
comments on one. Its forge use is limited to the session's draft pull request or merge request and
that request's branch: create, update, mark ready, view, merge, and delete the remote branch. Flow
never writes `GOAL.md` and never writes `adrs/`; the flow goal belongs only to its session
directory, and the decision board is never an ADR record.

## Codebase Mode

The Codebase mode is the fourth client-only view, opened from the mode rail. It exists for an
existing host project and is produced by seven independently triggerable discovery agents:
**Data Sheet**, **Contribution Agent**, **Testing Strategy**, **Naming Conventions**, **Coding
Conventions**, **Architecture & Boundaries**, and **Glossary Agent**. Each agent is one ACP turn
with its own prompt file, its own slash command, its own staging directory, and its own slice of
the published artifacts. Switching
to Codebase, opening a card, and switching its pages send no action request and start, stop,
reset, or clear nothing; all four views stay mounted, so native details, scroll state, and focus
survive. Codebase events render only in this view and never touch Goal Mode's activity, question,
or error state.

The Codebase sidebar opens a **Discovery** group with exactly seven entries
(`data-testid="discover-agent-tab"` with `data-agent` values `sheet`,
`discover-contribution`, `discover-testing-strategy`, `discover-naming-conventions`,
`discover-coding-conventions`, `discover-architecture-boundaries`, and `discover-glossary`),
labelled `Data Sheet`, `Contribution Agent`, `Testing Strategy`, `Naming Conventions`, `Coding
Conventions`, `Architecture & Boundaries`, and `Glossary Agent`. Selecting one opens its card
(`data-testid="discover-agent"` with the same `data-agent`). Each entry shows its own `running`
badge or `failed` badge. The Discovery group carries no run control: the Overview page owns Run
all, and no other page or sidebar entry starts it.
The same sidebar opens the established pages for `Overview`, `Glossary`, and `Contribution`
without a group heading, in that order. Once Codebase artifacts are published it also lists the
six skills `Testing Strategy`, `Naming Conventions`, `Coding Conventions`, `Architecture &
Boundaries`, `Glossary`, and `Contribution` under **Skills** (`data-testid="discover-tab"` with
`data-tab` values `overview`, `glossary`, `contribution`, `testing-strategy`,
`naming-conventions`, `coding-conventions`, `architecture-boundaries`, `glossary-skill`, and
`contribution-skill`); with no published artifact the **Skills** group and its header do not
render. The `contribution` entry carries `data-testid="discover-tab"`, `data-tab="contribution"`,
and the label `Contribution`; the `contribution-skill` entry carries
`data-skill="discover-contribution"` and follows `glossary-skill` directly.
The sidebar has no header, so its first entry is its mode's navigation. The active panel carries
`data-testid="discover-panel"` and the same `data-tab`.
Warnings appears as its own group with a count only while at least one warning exists; the sidebar
keeps no freshness group and no recent-notice list.

### Sidebar run state

Every sidebar entry whose page can start, or is produced by, an agent carries `data-run-state` with
exactly one of `idle`, `running`, `failed`, or `answer`, and renders a visible badge with the text
of the three non-idle values. `idle` renders no run badge. Existing counts, artifact-state meta
(including the Contribution skill's `missing`), and lifecycle badges stay exactly as they were.
Entries outside this contract carry no `data-run-state`.

The Codebase Overview entry is marked only by the full seven-agent Run all suite; starting a single
agent never marks it. Every other Codebase entry reads only its own agent:

| Sidebar entry | Test hook | State source |
|---|---|---|
| Overview | `discover-tab` `data-tab="overview"` | the seven-agent Run all suite |
| Data Sheet | `discover-agent-tab` `data-agent="sheet"` | the `sheet` agent |
| Contribution Agent | `discover-agent-tab` `data-agent="discover-contribution"` | that agent |
| Contribution page | `discover-tab` `data-tab="contribution"` | that agent |
| Contribution skill | `discover-tab` `data-tab="contribution-skill"` | that agent |
| Testing Strategy Agent | `discover-agent-tab` `data-agent="discover-testing-strategy"` | that agent |
| Testing Strategy skill | `discover-tab` `data-tab="testing-strategy"` | that agent |
| Naming Conventions Agent | `discover-agent-tab` `data-agent="discover-naming-conventions"` | that agent |
| Naming Conventions skill | `discover-tab` `data-tab="naming-conventions"` | that agent |
| Coding Conventions Agent | `discover-agent-tab` `data-agent="discover-coding-conventions"` | that agent |
| Coding Conventions skill | `discover-tab` `data-tab="coding-conventions"` | that agent |
| Architecture & Boundaries Agent | `discover-agent-tab` `data-agent="discover-architecture-boundaries"` | that agent |
| Architecture & Boundaries skill | `discover-tab` `data-tab="architecture-boundaries"` | that agent |
| Glossary Agent | `discover-agent-tab` `data-agent="discover-glossary"` | that agent |
| Glossary page | `discover-tab` `data-tab="glossary"` | that agent |
| Glossary skill | `discover-tab` `data-tab="glossary-skill"` | that agent |

The Overview entry keeps `data-testid="discover-running"` for its suite run badge. During Run all
the Overview is `running` and the current step's entries are `running`; a question on the step makes
both `answer`, and a step failure ends the step's entries and the Overview `failed` while later
agents stay `idle`. A successful suite returns every Codebase entry to `idle`.

The same vocabulary covers the other modes:

- **Goal**: the Implementation entry (`data-testid="open-implementation"`) is `running` while a
  manual implementation run or the lifecycle's current step executes and `answer` while that run
  waits for an operator question; its stage, `manual`, or `idle` meta never moves into the badge.
  The Skills entry (`data-testid="goal-skills-open"`) is `running` while skills preparation
  executes. Goal records no failed terminal state, so neither entry shows `failed`, and an
  operator stop is never relabelled a failure.
- **Issues**: the Overview entry (`data-testid="open-issues-overview"`) is `running` while the
  issues lifecycle runs, `failed` while it is failed, and `answer` while a running issue agent has a
  pending question, alongside its lifecycle badge and queue summary. The Draft goals entry
  (`data-testid="open-issues-drafts"`) is `running` while any draft elaboration runs, `failed` when
  the most recent elaboration failed, and `answer` while one waits for an operator question.
- **Flow**: the Overview entry (`data-command="open.flow.overview"`) and the Session `Status` entry
  are `running` while `flow.status` is `running` and `answer` while a Flow question is pending; the
  `stopped` and `merged` badges stay as they are.
- **Devboard**: each background-agent entry (`data-testid="open-devboard-<id>"`, with its
  `data-testid="agent-state-<id>"` lifecycle badge) carries `data-run-state` matching that
  lifecycle: `running` for `running` and `starting`, `failed` for `failed`, and `idle` for `stopped`
  and `stopping`. Its badge text, tone, and issue count do not change, and a future pending question
  makes the entry `answer`.

No menu interaction sends a frame or starts an agent: every value is derived from the snapshot the
dashboard already delivers, so a reload during a live run restores the same entries, and a finished,
stopped, or failed run clears `running` everywhere it was marked.

## Discovery agent cards

One card per agent carries its run state (`data-testid="discover-agent-status"` with
`data-state` `idle`, `running`, `succeeded`, or `failed`), its run tag
(`data-testid="discover-agent-run-tag"`) and Stop control (`data-testid="discover-agent-stop"`)
while it runs, a Start control (`data-testid="discover-agent-start"`), and its own pending
question. A card carries no activity log: the run tag shows the latest line for the agent that is
running. An error the agent reported stays on its card (`data-testid="discover-agent-error"`), so
it raises no notification-region entry and no other Codebase page shows it; the agent's sidebar
entry carries the `failed` badge.
`codebaseQuestion`, `codebaseStarted`, and `codebaseStopped` carry `agent`, so no card shows
another agent's question.

| Agent | `data-agent` | Command | Prompt file |
|---|---|---|---|
| Data Sheet | `sheet` | `/discover-sheet` | `.devboard/prompts/discover-sheet.md` |
| Contribution Agent | `discover-contribution` | `/discover-contribution` | `.devboard/prompts/discover-contribution.md` |
| Testing Strategy | `discover-testing-strategy` | `/discover-testing-strategy` | `.devboard/prompts/discover-testing-strategy.md` |
| Naming Conventions | `discover-naming-conventions` | `/discover-naming-conventions` | `.devboard/prompts/discover-naming-conventions.md` |
| Coding Conventions | `discover-coding-conventions` | `/discover-coding-conventions` | `.devboard/prompts/discover-coding-conventions.md` |
| Architecture & Boundaries | `discover-architecture-boundaries` | `/discover-architecture-boundaries` | `.devboard/prompts/discover-architecture-boundaries.md` |
| Glossary Agent | `discover-glossary` | `/discover-glossary` | `.devboard/prompts/discover-glossary.md` |

Seven command wrappers under `.devboard/omp/commands/` carry the same seven names. A wrapper also
runs without a dashboard: it reads `.devboard/prompts/discover-standalone.md`, creates an isolated
worktree under `<host>/.worktree/`, creates a private staging directory under the invoking
checkout, runs the agent prompt against the worktree, finalizes the staged slice into the worktree
with `devboard codebase finalize`, commits the Codebase artifacts, and lands them with one
`devboard land` call. `devboard codebase staging` creates the temporary run directory and prints
its path; `devboard codebase finalize --agent <id> --staging <dir> --repo-dir <worktree>` validates
that slice and writes the final artifacts there. The dashboard still supplies staging and
publishes on peer exit; the standalone path changes no server behavior.

No two agents share a prompt file, and each turn stages only its own slice through the Devboard
MCP staging tools: `discover_sheet_stage`, `discover_contribution_stage`,
`discover_glossary_stage`, `discover_significance_stage`, and `discover_skill_stage`. Each tool
writes the same staged path the server publishes and returns the path and identity it wrote; no
prompt asks for a staged file written by hand. A prompt may name `.omp/codebase/sheet.json` and
`.omp/codebase/glossary/` as optional reference it reads, but no agent needs another agent's
artifact to succeed.

Every card renders its own prompt file's complete bytes in the read-only region
`data-testid="discover-agent-prompt-text"`, a scrollable monospace `<pre>` inside
`data-testid="discover-agent-prompt"`. The bytes are the same in a harness source checkout and an
installed host, and the header keeps the `Read-only here` subtitle with no source-only marker. No
card renders `discover-agent-prompt-editor`, `discover-agent-prompt-save`,
`discover-agent-prompt-chat-log`, `discover-agent-prompt-message`, or
`discover-agent-prompt-send`, and no `editable` field rides in the prompt payload. A read failure
shows `discover-agent-prompt-error`; opening a card writes no file and starts no peer.

Every Codebase page shares one frame: an optional uppercase eyebrow, one `h1`, a subtitle, an
optional meta row, and a right-aligned action group. The Overview frame holds the repository as
`owner/name` from its GitHub remote (falling back to the directory name when no remote names one;
the full path stays in the tooltip), the discovery date, and the single
filled run action, which runs all seven agents. Staleness is not repeated on the sheet: the activity
bar and the status bar report it. While a run exists, the active agent's card carries a run tag
in its header: a status dot, the agent label and `run in progress`, the age, the latest
activity line, and Stop. A queued question region follows on that card while a question waits.
The sheet follows: Platform, Delivery, Stack, External boundaries, and Shared kernels in the facts
column on the left, and Commands, Testing, Quality gates, and Bounded contexts in the main column
on the right.
The manual-testing strip is the last region of the page, so a source checkout never pushes it above
the project identity. One notice stack renders above the page: an error that names no agent (a
clone refusal, a read failure) and an interrupted-run notice. A run failure names its agent, so it
stays on that agent's card and no other Codebase page carries it.

The Glossary row is a plain section link: it has no disclosure control and no nested submenu, so
individual terms are never repeated as sidebar menu items. A term opens from its row on the
Glossary page.

With no published artifacts the Overview page shows the header's first-run explanation and a
`Crawl project` button (`data-testid="codebase-start"`); with artifacts it shows `Re-crawl`.
The button is the only Run all control in the interface and runs all seven agents. It is disabled
when the socket is not open, while any discovery agent or Run all is active, or while Goal or Flow
work is active, and the title names the reason. A start never happens on page load, reconnect, mode
switch, or page switch. A start requires no `GOAL.md`, no prepared skill, a clean tree, or a forge
account; it is accepted on a host with a dirty tree and no goal document.

The Glossary page carries the same bar for the Glossary Agent, and every skill page carries the bar
for the agent that authored it. Their bar shows only that agent's run state, activity, and pending
question. The Glossary page's control starts or stops that one agent, never the seven-agent Run
all. A skill page is a published artifact, so it offers no start or re-run control; it carries only
the stop for a live run of its agent, and re-running that agent stays on its own Discovery page.
The warnings page follows the seven-agent suite and carries no start or stop control.

**One at a time.** A card's Start and the Glossary page's control each send
`codebaseAgent { agent }`. The server starts exactly one ACP peer whose working directory is
the active target root, whose prompt is exactly `<that agent's command> <staging-dir>`, and whose
staging directory is `<target>/.omp/codebase/staging/<run-id>/`. No other agent starts. While any
discovery agent or Run all is active, every other Start control is disabled with a title naming the
reason, and a programmatic `codebaseAgent` for another agent is refused with one `codebaseError`
and spawns no peer. **Run all** runs the seven in this fixed order: `sheet`, `discover-glossary`,
`discover-testing-strategy`, `discover-naming-conventions`, `discover-coding-conventions`,
`discover-architecture-boundaries`, `discover-contribution`. The agents run one at a time, and
each successful agent publishes its slice before the next starts. The first failure or stop halts the sequence: the
failing agent reports one error, every slice already published stays published, no later agent
starts, and later cards stay idle. Run all is disabled while an individual agent runs, and
individual starts are refused while Run all runs.

The run is server-owned: closing the browser or switching views does not stop it. A reconnect
receives `codebaseState`, the active agent's `codebaseStarted`, every recorded activity line, and
any pending question before its own command replies, plus each card's prompt state. The agents are
not an interview: an ambiguity is recorded as `unknown` with a reason, never a blocking question.
`answerCodebase` with the pending id and a non-empty value answers it once; a second answer, a stale
id, or an empty value is refused with one `codebaseError`. `stopCodebase` closes the active peer,
clears the pending question, removes its staging, marks that agent failed, broadcasts
`discoverStopped { completed: false, agent, mode }`, and leaves every published artifact
byte-identical; it spawns no replacement peer.

Codebase uses REST at `/codebases`. The page polls `GET /codebases/workspace` and posts its
actions: `POST /codebases/agent-scans` (with `agent`), `POST /codebases/scans` (Run all),
`DELETE /codebases/scans`, `POST /codebases/answers` (with `id` and `value`),
`POST /codebases/remotes`, `PATCH /codebases/remotes`, `DELETE /codebases/remotes/{url}`, and
`DELETE /codebases/remote-selections`. The API also accepts `PUT` and `DELETE` on
`/codebases/glossary-terms/{id}` (with `context`, and a non-empty `reason` for a rejection) for
the glossary decisions. `POST /codebases/setup-scans` with `step` (`design` or `ast-grep`) starts
one setup peer and `DELETE /codebases/setup-scans` stops it; the state payload's `setup` array
names each step's `satisfied` state, its `reasons`, and its live `error`, and `setupRun` carries the
live step, run id, start time, and activity. Setup steps belong to the served checkout: a saved
remote target's payload carries no setup step and refuses a setup start.
tooling, but the Glossary page does not use them. An unknown agent value, a non-string agent, or a
start while another discovery run is active is refused with one `codebaseError`, changes no
artifact, and spawns no peer. The workspace representation carries `codebaseState`,
`codebaseStarted`, `codebaseActivity`, `codebaseQuestion`, `codebaseStopped`, `codebaseError`, and
the prompt frame `codebasePromptState`; it never carries `activity`, `question`, `error`,
`runStarted`, or `runStopped` for Codebase. `codebaseState` keeps the active and interrupt
flags, staleness, warnings, the busy reason, the last read error, the manifest, freshness, sheet,
repository links for installed packages, the VS Code handoff for each Overview path reference
(`overviewLinks`, keyed by the displayed text), `contribution` (the published contribution
document or `null`), glossaries, per-concept usage and examples measured from the host's
documentation and source, `glossarySignificance` keyed by bounded context and then concept id with
`{ score, reason }` values, decisions, and every published skill with baseline text, live text,
hashes, and state. It adds `activeAgent`, `questionId` (the decision the run is waiting on, or
`null`, so a page drops a question another page answered), `runningAll`, and `agents`: the seven
cards in sidebar order with `id`, `label`, `command`, `state`, `startedAt`, `endedAt`, `error`,
and `prompt` (`{ agent, text, error }`).
`codebaseQuestion`, `codebaseActivity`, and `codebaseStopped` carry `agent`; a question also
carries `id`, `message`, and `options` of `{ label, description?, recommended }`.

When the peer exits, the server publishes only the triggered agent's slice. Publication parses the
staged documents itself and publishes only the artifacts that agent owns; there is no separate
post-write validation phase and no re-ask. A failure, stop, invalid, unreadable, or incomplete slice
publishes nothing: its staging is removed, one `codebaseError` names the reason, and the agent's
previous artifacts and every other artifact stay byte-identical. Parsing reads only the staged
slice, the human decisions the glossary merge requires, and the live-skill state that agent owns;
it never requires another agent's sheet, glossary, or skill to exist, so a host with no published
artifacts can publish any one slice and the Overview, Glossary, and skill pages render their absent
or empty states without a `codebaseError`.
Published artifacts are read from disk when a client connects, so no prior run in the process is
required; an unreadable or invalid published artifact is reported with one `codebaseError` and the
files are never overwritten.

| Agent | Owned artifacts |
|---|---|
| `sheet` | `.omp/codebase/sheet.json` |
| `discover-contribution` | `.omp/codebase/contribution.json`, `.omp/codebase/skills/discover-contribution/SKILL.md`, `.omp/skills/discover-contribution/SKILL.md` |
| `discover-testing-strategy` | `.omp/codebase/skills/discover-testing-strategy/SKILL.md`, `.omp/skills/discover-testing-strategy/SKILL.md` |
| `discover-naming-conventions` | `.omp/codebase/skills/discover-naming-conventions/SKILL.md`, `.omp/skills/discover-naming-conventions/SKILL.md` |
| `discover-coding-conventions` | `.omp/codebase/skills/discover-coding-conventions/SKILL.md`, `.omp/skills/discover-coding-conventions/SKILL.md` |
| `discover-architecture-boundaries` | `.omp/codebase/skills/discover-architecture-boundaries/SKILL.md`, `.omp/skills/discover-architecture-boundaries/SKILL.md` |
| `discover-glossary` | `.omp/codebase/glossary/<context>.glossary.yaml`, `.omp/codebase/significance.json`, `.omp/codebase/skills/discover-glossary/SKILL.md`, `.omp/skills/discover-glossary/SKILL.md` |

Artifacts live only under the host: `.omp/codebase/manifest.json`, `.omp/codebase/sheet.json`,
`.omp/codebase/contribution.json`, `.omp/codebase/decisions.json`,
`.omp/codebase/significance.json`,
`.omp/codebase/glossary/<bounded-context>.glossary.yaml`,
`.omp/codebase/skills/<skill>/SKILL.md` for the generated baselines, and the live
`.omp/skills/<skill>/SKILL.md`. Staging mirrors only the triggered agent's relative layout without
`manifest.json` or `decisions.json`, and the staged sheet omits freshness. The manifest carries a
schema version, the discovery fingerprint, the publication time, the run id, the sheet's structural
digest or `null` before the sheet agent has published, one structural digest per published
glossary, the published skill names, each live skill's baseline and current hash, each skill's
edited or missing state, and artifact paths relative to the host; it contains no secrets and no
absolute path. `.omp/codebase/manifest.json` and `.omp/codebase/decisions.json` are rewritten as
bookkeeping and always name every artifact that is present. A manifest written by this code carries
`paths.significance: ".omp/codebase/significance.json"` once the glossary agent has published; a
manifest without that path predates the significance sidecar and is read as legacy, with no error.
`paths.contribution: ".omp/codebase/contribution.json"` appears once the Contribution Agent has
published; a manifest without it predates the contribution sheet, and an unreadable contribution
file leaves every other published artifact readable and reports no error.

`sheet.json` is the canonical data sheet, with top-level keys in the fixed order `schemaVersion`,
`definition`, `stack`, `deployment`, `environments`, `commands`, `branching`, `testing`,
`architecture`, `ci`, `runtime`, `dependencyMap`, and `delivery`. It has a freshness header naming
the project, the short commit, the dirty flag, the discovery time, and the stored fingerprint. The
Overview page is a project sheet, not a card grid. A masthead
(`data-testid="discover-freshness"`) carries the project name, the project definition below it when
the crawl recorded one, and the discovery date. The commit, the dirty flag, and the staleness flag
stay in the sheet and the state payload but render no header badge. Below the masthead the sheet is
one bounded two-column spine:
`Platform`, `Delivery`, `Stack`, `External boundaries`, and `Shared kernels` in the facts column,
and Commands, Testing, Quality gates, and Bounded contexts in the main column on the right. Every
section is one panel decision carrying `data-testid="discover-card"` and `data-field`, with the same
header, body, and chip, fact, or table content. Below 1240px viewport
the columns collapse into one in reading order.
Tables grow with the page; neither a panel nor a card shrinks below its rows, and none scrolls
inside the page. Every non-`unknown` leaf
carries at least one sorted, unique repository-relative evidence path, symbol anchor, or safe git
fact and a confidence of `observed`, `declared`, `inferred`, or `unknown`; `unknown` carries empty
evidence and a short reason. Confidence labels, evidence paths, the `Not observed` ledger, the
repeated dependency map, and the static lead and note prose are not rendered; the stored facts and
the sheet's confidence and evidence stay unchanged. The definition is exactly one sentence of at
most 240 characters; every value and list entry is a single line of at most 160 characters. A
`dependencyMap.routes` entry keeps its leading `/` as part of the HTTP path; that slash is not an
absolute host path. The
sheet covers the short platform stack (languages, runtimes, package managers, frameworks, and
major tools by name, not individual dependencies or version numbers), customer-facing deployment
(artifact class, artifact, target, and pipeline sources), every environment (at least `production`,
whose purpose states how changes reach it), exact main commands (with `unknown` for an unobserved
command), branching strategy and model, test levels and pyramid, architecture contexts and their
directed dependencies plus boundaries, CI provider, triggers, jobs, and quality gates, and the
three mandatory sections: runtime inventory, entry-point and dependency map, and delivery and
versioning. It never guesses, invents an additional environment, copies README prose, or records a
configuration value; a claim it cannot ground is `unknown`.

Main commands render as a two-column `Task`/`Command` table of the observed commands, `$`-prefixed,
with no header row, under an `N of 8 commands found` count. That count is a disclosure
(`data-testid="discover-command-coverage"`): activating it lists every one of the eight command
slots, and a slot the crawl did not find renders a muted `not found` placeholder whose title
carries the unknown reason. A `tryOut` command is listed only when it is a hands-on entry point
that no other recorded command aliases. A command the host manifest declares as a script is shown
as its invocation — `npm test` for `scripts.test`, `npm run <name>` for any other script — instead
of the program the script expands to; the recorded program is the chip's tooltip. Every command,
path, package, and boundary value uses the same inline code chip (`.code-chip`); no surface has a
second inline-code presentation. Testing shows the test total, then a
`Level`/`Tests`/`Command` table (`data-testid="discover-pyramid"`).
`Command` is the narrowest declared invocation for that level. Only a level that carries a test is
listed and counted; a recorded level with no test case is omitted, so a sheet cannot claim a
second level while its table holds none. Every listed level states an exact test count, never
`count unknown`. No pyramid graphic is drawn. Quality gates render as a headerless single-column
table (`data-testid="discover-quality-gates"`): each row names a required CI gate, and the gates
are not repeated among the Delivery facts. Runtime, deployment, CI, and branching use compact
`dt`/`dd` facts whose list values are comma-separated.
Every section of the data sheet is one panel decision with the same header, body, and chip, fact,
or table content. The facts column holds `Platform`, `Delivery` (deployment, CI, and branching
facts), `Stack`, `External boundaries`, and `Shared kernels`; the main column holds `Commands`,
`Testing`, `Quality gates`, and `Bounded contexts`.
`Bounded contexts` shows context rows with the name, responsibility, and entry points, then the
dependency direction as a fact. No dependency graph is drawn.
`External boundaries` (`data-field="external-boundaries"`) and `Shared kernels`
(`data-field="shared-kernels"`) are compact chip decisions: one chip per external system
(`data-testid="discover-external-boundaries"`) and one per kernel.
An external boundary leaf recorded `unknown` states its reason there, a missing leaf says no
external boundary was recorded, and the observed empty list renders `None detected.` as the
decision's only line. The repository path of a bounded context is not rendered.
External boundaries name only external systems — a remote API or service, a message broker, a
database, or an identity provider the host integrates with across its own process and artifact.
Language and runtime built-ins describe internal architecture, so `node:child_process`,
`node:worker_threads`, and other concurrency primitives are never boundaries; a host that integrates
with no external system shows `None detected.` in that decision instead of an invented entry or
`unknown`.
`Stack` is a chip decision in the facts column; a chip whose package is installed
under `node_modules/` becomes a link to the repository its manifest declares, and every other chip
stays plain text. Stack chips and the Platform `languages` and `runtimes` facts name the
technology without a version number, so a recorded `PostgreSQL 15` renders as `PostgreSQL` and a
duplicate name collapses to one chip; the sheet's stored values stay unchanged. Environments is
`unknown` here and is not listed. The delivery section, the deployment pipeline sources, and the
runtime `versions` fact stay hidden. A sheet with no observed test level and a glossary with no
matching term keep an explicit empty state.

Every Overview reference that resolves to an existing file or directory in the host checkout is a
link: its text is the displayed repository-relative path and its `href` is a `vscode://file/` URL
carrying that path's absolute location, so activating it — by click or by Tab and Enter — opens
the file or folder in the developer's local VS Code while the dashboard page stays on Codebase →
Overview. The rule covers the bounded-context entry points, the `manifests` fact, and the shared
kernels. A reference that names no existing path stays its plain `.code-chip` text with no anchor
and no `href`, and a value that is absolute, carries a `..` segment, or resolves outside the
checkout — including through a symlink — never becomes a link. The sheet's own string rule already
refuses an absolute value, so one never reaches the page at all. A retained remote project publishes
bytes for no live tree, so its Overview renders no path links. Stack, command, external-boundary,
test-level, and dependency-direction values never link; a stack chip keeps its `https://` package
repository link.

### Contribution sheet and contribution skill

The Contribution page is the third ungrouped Discover section, directly below Glossary. Its
sidebar entry carries `data-testid="discover-tab"`, `data-tab="contribution"`, and the label
`Contribution`; selecting it opens `data-testid="discover-panel"` with `data-tab="contribution"`,
whose body carries `data-testid="discover-contribution"`. With nothing published the body states
that no contribution sheet is published. Once published it renders nine
`data-testid="discover-contribution-section"` elements, in this fixed order and with these
`data-section` values: `workflow`, `testing`, `pull-request-style`, `pull-request-size`,
`conventions`, `review`, `documentation`, `hotspots`, and `evidence`. Each fact renders its value,
or an explicit `Not recorded.` empty state when its confidence is `unknown`; the page renders no
evidence chip, no confidence label, and no separate unknowns ledger, matching the Data Sheet page.
The evidence section itself carries the merged sample size, the merge window, the forge and host,
the count of closed-unmerged pull requests, and one line per unknown fact with its reason. The
freshness header renders the publication time, and staleness is reported by the mode rail and
the status bar exactly as it is for the Data Sheet.

The Contribution Agent card is the second entry in the **Discovery** group, directly after Data
Sheet: `data-testid="discover-agent-tab"` with `data-agent="discover-contribution"` and the label
`Contribution Agent`, its command `/discover-contribution <staging-dir>`
(`data-testid="discover-agent-prompt-command"`), and its prompt file
`.devboard/prompts/discover-contribution.md` (`data-testid="discover-agent-prompt-text"`). The
command wrapper is `.devboard/omp/commands/discover-contribution.md`; no other agent uses either
file. A trigger stages exactly `contribution.json` and
`skills/discover-contribution/SKILL.md` under `<target>/.omp/codebase/staging/<run-id>/`. The
server reads only that slice: it validates the document and the skill and publishes exactly
`.omp/codebase/contribution.json`, the baseline
`.omp/codebase/skills/discover-contribution/SKILL.md`, and the live
`.omp/skills/discover-contribution/SKILL.md`. `.omp/codebase/manifest.json` and
`.omp/codebase/decisions.json` remain the only bookkeeping files it rewrites; every artifact owned
by another agent stays byte-identical. A failed, stopped, invalid, unreadable, or incomplete slice
publishes nothing, reports one `codebaseError`, and removes staging. This agent never requires the
sheet, a glossary, or another skill to exist; on a host with no published artifacts it publishes
its own slice while every other page keeps its existing absent or empty state.

`contribution.json` stages `schemaVersion: 1`, a `source` object, and the `workflow` and `testing`
facts. `source` names the forge and host, the merged sample, the sorted closed-unmerged numbers,
the merge window, or a one-line `unavailable` reason. Each merged record carries its number, title,
body, merge time, additions, deletions, changed-file count and paths, test-file and
documentation-file counts, labels, draft flag, approval count, check names, commit subjects and
bodies, head branch, forge merge method, and referenced issue numbers. Each workflow or testing
fact carries its key, a value when known, at least one repository- or forge-relative evidence
entry, and a confidence of `observed`, `declared`, or `inferred`; an unknown fact carries no value,
empty evidence, a one-line reason, and `unknown`. The server derives `pull-request-style`,
`pull-request-size`, `conventions`, `review`, `documentation`, `hotspots`, `evidence`, and the
three-exemplar sample from `source`, so every statistic is computed from the same merged records
the page reports.

Only pull requests the forge records as merged feed a style, size, convention, review,
documentation, hotspot, or sample field. Closed pull requests that were never merged are counted
in `evidence` and never become an exemplar or a size statistic; `source` records only their
numbers, so no closed-unmerged description can reach the artifact or the skill. The merged sample
is read through the repository's one forge-auth resolution for GitHub, GitLab, and Gitea, read-only;
the run never writes to the forge and never copies a token, credential, or URL with user info into
an artifact. With no credential or no network the forge-derived facts are `unknown` with that
reason, the git-derived `workflow` and `testing` facts still publish, the page shows the unknown
empty state, and the skill still publishes from the git-derived evidence. The existing crawl
exclusions apply: `.devboard/`, `.worktree/`, `.git/` internals, every path under `.omp/`, caches,
build outputs, and ignored paths are never read or cited.

The published contribution skill carries `name: discover-contribution`, a one-sentence
`description`, `metadata.devboard-managed: "true"`, `metadata.devboard-family: "discover"`, and
`metadata.devboard-skill: "contribution"`. Its body opens with one `#` heading, then imperative
bullets, then a `## Exemplars` heading and the quoted complete descriptions of the three most
recently merged pull requests (fewer when the sample is smaller), each introduced by
`> PR #<number> — <title>` and quoted verbatim. The bullets state the target size range derived
from the merged statistics, the required description structure and section order, the tone,
length, and vocabulary targets, the exact commands and test evidence, issue linking, commit and
branch conventions, the review and CI gates, and the documentation or changelog expectation, and
name `.omp/codebase/contribution.json`. The secret and absolute-host-path guards read the authored
bullets and every other authored field; they never read a merged pull request's quoted title or
body, in the skill or in `contribution.json`, so a merged body that names a system path or carries
a token shape publishes verbatim and no redaction is possible. With no merged evidence the body
states that the pull-request-derived rules and exemplars are unknown and why, and carries only the
git-derived rules. The skill is read-only on its page exactly like the other Discover skills:
`contribution-skill` in the **Skills** group renders the same `discover-skill-text` region and
status, an edited live skill survives a re-crawl, an unedited one is replaced by the new
baseline, and a deleted one shows `Live file missing` with its generated baseline. Two runs against
the same commit and merge set publish structurally identical contribution artifacts apart from the
publication time, the freshness header, and bounded prose.

The Glossary page and `.omp/codebase/glossary/` implement the UbiLang glossary format: one YAML
document per bounded context named `<bounded-context>.glossary.yaml`, top-level `boundedContext`,
`titles`, and `concepts`, and concepts carrying `id`, `prefLabels`, `altLabels`, `hiddenLabels`,
`definitions`, `scopeNote`, `example`, `historyNote`, `status`, `origin`, `standardRef`, `kind`,
`grounding`, `broader`, and `related` in that order. Fields are camelCase, enum values use the
standard's snake_case spellings, ids are unique kebab case, every concept has an English preferred
label and at least one `en` definition, and every label language is `en` or `de`. No undeclared
field is written. Every concept has at least one grounding of the form
`code:<repository-relative path that exists>` or `model:<name that appears in the host>`; an
ungrounded candidate is omitted. The crawl stages
`status: unconfirmed` with `origin: owner` or `standard` for a term found in code or documentation,
and `status: proposed` with `origin: llm` for a name it proposes for an existing unnamed concept;
it never writes `confirmed`, `deprecated`, or `invalidated`. On publication the server confirms
every newly crawled term, so the published glossary contains only confirmed terms unless an
earlier operator decision invalidated one. The page groups terms by context and offers search; it
shows no status filter, status badge, or per-term control, and it hides invalidated terms. Each
context card holds a table with `Kind`, `Term`, `Significance`, `Definition`, and an unnamed
examples column; the Kind, Term, Significance, and examples columns have the same fixed widths in
every context card, the term reads in bold, and the examples cell lists the identifiers that name
the concept in the host's code. The table grows with the page, neither the card nor the table
scrolls inside a panel, and long definitions wrap; each term carries `data-testid="discover-term"`,
`data-context`, `data-id`, `data-status`, `data-kind`, `data-significance`, and `data-examples`, and
each context carries `data-testid="discover-context"`. The context heading shows its title, falling
back to the context id only when no title exists. Every Kind value carries a Lucide icon colored by
kind: entity, event, field, role, actor, value, and rule each use a stable token. The search field
centers its placeholder vertically.

The crawl authors each concept's significance; the server never derives a score from occurrence
counts. The crawl includes only project-significant entities in a glossary, omits generic framework,
library, language, and UI vocabulary such as `option`, `hook`, or `command` unless the host defines
that exact term as a project concept grounded in at least two distinct host files, and stages a
score from `0` to `100` with a one-line reason for every included concept, where 50 is the
significance floor and a lower score means an incidental term. `glossary/significance.json` is the
staged sidecar; the server validates it, then publishes it atomically as
`.omp/codebase/significance.json` beside the glossary artifacts. Its shape is
`{"schemaVersion": 1, "contexts": {"<boundedContext>": {"<concept-id>": {"score": 0, "reason":
"One line of evidence."}}}}`. The run fails with one `codebaseError` and publishes nothing when the
sidecar is absent, is not valid JSON or not an object, carries a top-level key other than
`schemaVersion` and `contexts`, carries a `schemaVersion` other than `1`, names a context or concept
the staged glossaries do not stage, omits a staged context or concept, carries an entry key other
than `score` and `reason`, carries a score that is not an integer from `0` through `100`, or carries
a reason that is empty, multi-line, longer than 160 characters, an absolute path, or a secret. A
rejected sidecar leaves the previously published sheet, glossaries, manifest, decisions, sidecar,
baselines, and live skills byte-identical. A concept preserved from an earlier human decision but
absent from the staged sidecar is published unscored rather than rejected. Scores are excluded from
the glossary digest and the sheet digest, so changing only a score moves no digest.

The Glossary page orders each context's rows by significance descending, with unscored concepts last
and ties broken by the displayed term label, and it renders the score in the `Significance` column;
an unscored concept reads `—`. When at least one published concept is scored, a `Significant only`
control (`data-testid="discover-glossary-significant"`) is present and checked by default, and the
floor slider (`data-testid="discover-glossary-threshold"`) spans `min="0"` to `max="100"` with
`value="50"`. With the control checked, a concept is listed only when it matches the search and
either has no score or scores at or above the slider value; clearing it lists every term matching
the search and disables the slider. The subtitle reports the visible terms, the total terms, and the
active floor, the sidebar glossary count stays the published term count, and the search, filter, and
slider compose. The search field, the `Significant only` switch, and the valued floor sit in one
bounded toolbar row. A glossary published before the sidecar existed keeps its concepts and stays
unfiltered: every term is visible, each Significance cell reads `—`, and the switch and slider are
disabled. An invalidated term never appears. A glossary row is read-only: it carries no activation
command, no focus target, and no single-term page. The server still measures per-concept usage and
examples for the row's examples cell, but `glossaryUsage` never decides which term is listed or in
which order.

Confirmation is automatic, so the Glossary page offers no `Confirm` or `Reject` control.
`confirmGlossaryTerm` still succeeds only for a term that is proposed or unconfirmed, and
`rejectGlossaryTerm` requires a non-empty reason and changes a proposed, unconfirmed, or confirmed
term to `invalidated`; neither is reachable from the page. Both append a dated decision to
`decisions.json` with the context, id, action, reason when rejecting, and date, never adding a
field to the YAML, and the change survives reload, reconnect, and restart. A later crawl preserves
every confirmed or invalidated concept's labels, definitions, notes, status, origin, standard
reference, kind, and related ids; it may refresh grounding and add confirmed concepts, but it never
resurrects an invalidated id, never overwrites a human decision, and removes an undecided concept
only when the new crawl no longer grounds it. A malformed or structurally invalid glossary fails
the run atomically with one `codebaseError` naming the file and rule.

A published glossary is crawl evidence: its grounding is proved against the host when the crawl
publishes it, never again on read. A deleted or renamed source file leaves the published set
readable and stale instead of hiding every artifact and failing the next crawl on the previous
glossary; only a staged glossary is checked against the live host.

A successful run publishes exactly six skills under `.omp/skills/`: `discover-testing-strategy`,
`discover-naming-conventions`, `discover-coding-conventions`,
`discover-architecture-boundaries`, `discover-glossary`, and `discover-contribution`. Each is a
directory containing `SKILL.md` whose frontmatter has `name` equal to the directory, a non-empty
`description` of at most 1024 characters, `metadata.devboard-managed: "true"`,
`metadata.devboard-family: "discover"`, and `metadata.devboard-skill` naming its role. The bodies
are project-specific and directive: one imperative bullet per rule, and no bullet names a source,
test, manifest, or CI path — an exact command may still contain one. The contribution skill is the
one exception to the no-prose rule: after its bullets it carries the verbatim quoted exemplar
blocks described above. A bullet never says where a rule was observed: no evidence clause,
file name, directory name, or path outside an exact command, so the skill carries policy and the
sheet carries provenance. Testing strategy states levels, pyramid, commands, fixture roles,
coverage expectations, and how to add a test; naming conventions state canonical terms, casing, and
rejected aliases; coding conventions state patterns, error handling, typing, async, logging,
dependencies, formatting, and prohibited constructs; architecture and boundaries state contexts,
entry points, dependency direction, persistence, integrations, and prohibited cross-boundary
imports; the glossary skill names the canonical glossary directory, the confirmed and rejected
rules, and the proposal process. From the host
root, a new `omp` session lists the six (`omp skill list`) and loads their bodies as skills, so
every implementation agent in that host discovers the set with no extra configuration.

Each skill has a page that shows the whole `SKILL.md` as read-only text
(`data-testid="discover-skill-text"`), with no rendered preview, no split pane, and no editor. The
page header holds only the skill's page title. The panel header is one 44px row: the skill's
relative path, `<skill>/SKILL.md`, with the skill name emphasized and the file name muted, sits on
the leading edge. The page renders no `discover-skill-save`, `discover-skill-restore`, or
`discover-skill-dirty`, and no state badge, status pill, or purpose line, because the sidebar
already flags `edited` or `missing` on the skill entry. The text is the live file when it exists
and the generated baseline while it is missing, including the contribution skill.

A later run compares each live hash with its last baseline: an unedited skill is replaced, an
edited skill is preserved byte for byte with its new baseline published beside it, and a skill
the developer deleted is not recreated but keeps rendering its generated baseline with the
sidebar flagging it `missing`. A generated name colliding with a prepare-family, unmanaged, or
different Discover skill fails the run and publishes nothing.

The goal lifecycle's skill prerequisite accepts a managed skill from either family: at least one
prepare-family or Discover skill is enough for `Start implementation`. `getSkills` and `skillsState`
carry `name`, `description`, `family` (`prepare` or `discover`), and `state` (`generated`, `edited`,
or `missing`), and a managed skill with no `devboard-family` field belongs to `prepare`. The Skills
page is one `data-testid="skills-table"` with a `data-testid="skill"` row per skill: a row shows the
skill name and its description and is a link, not a disclosure — a click or Enter opens that skill's
own page (`data-testid="skill-page"`) with its rendered document and file path, and Back to skills
returns to the table. The sidebar's one Skills entry keeps the skill count and never lists a skill
name, so the table is the only place the prepared skills are enumerated. Both families appear, and
every prepare-family row carries a Delete control that confirms before removing that one skill.
Prepare Skills replaces only its
own family, and its contradiction review covers its family plus hand-authored unmanaged skills, so
a project-specific Discover directive cannot fail a project-agnostic preparation. Discover's
generated baselines must agree with each other and with the glossary; a contradiction there fails
the run, while a contradiction introduced by a developer's skill edit is a non-blocking warning in
the read-only skill view and never changes the file.

The sheet and every glossary are canonicalized before publication: fixed schema key order, arrays
sorted by stable identity, evidence sorted and de-duplicated, and enums in fixed spelling. The
structural digest excludes volatile fields (`discoveredAt`, fingerprint timestamps, run id, and
publication time) and bounded prose (the definition, glossary titles, definitions, scope notes,
history notes, and unknown reasons); skill bodies and descriptions are not part of it. Two runs
against the same unchanged host fingerprint produce the same sheet digest and the same digest for
every unchanged glossary, while bounded prose may differ. The fingerprint covers the host `HEAD`
and the content of tracked and untracked non-ignored files, excluding `.devboard/`, `.worktree/`,
`.omp/codebase/`, `.omp/skills/`, VCS internals, and ignored files. Only regular files are read:
a symlink contributes its target string and a FIFO, device, socket, or other special entry a type
marker, so the fingerprint never opens one; a regular file's content streams through the hash in
fixed-size chunks, so a large file cannot exhaust memory. Each digest and the aggregate are cached
by the file listing plus size, timestamps, and inode, so an unchanged host is not re-read and a
reconnect or refresh costs no file reads. The manifest stores the fingerprint, and `stale` is true
only when the current fingerprint is readable and differs. The cache holds digests only; every
accepted start reads the host again.

Every discovery agent's turn is read-only with respect to the host. It reads files and safe read-only git facts
(`git rev-parse`, `git log`, `git branch`, `git status`, `git ls-files`) only; they never run a
project command, test, build, package manager, install, web fetch, or forge query, and the only
network traffic is the model endpoint that serves the peer. Each turn excludes `.devboard/`,
`.worktree/`, `.git/` internals, `.omp/`, dependency caches, build outputs, and ignored files, but
reads `README`, `AGENTS.md`, `GOAL.md`, `adrs/`, manifests, configuration, source, tests, and CI
files that remain. It never modifies `GOAL.md`, `adrs/`, or host source and never writes
`.omp/codebase` or `.omp/skills` directly; its only write is the staging directory. Environment
and configuration names may be recorded, but their values, tokens, credentials, private URLs, and
URLs with user info are never copied into an artifact.

A discovery run is active work. While one agent or Run all runs, `startRun`, `startLifecycle`,
`resumeLifecycle`, `reviseGoal`, `createGoal`, `prepareSkills`, every Flow start, and a
second `codebaseAgent` or `codebaseProject` are refused with one error naming the active run and
spawn no peer; view and tab switching, read-only commands, and `resetImplementation` stay
available. While any Goal or Flow work is active, a discovery start is refused with one
`codebaseError` naming the active work.
`restartServer` with `whenIdle: true` treats a discovery run as active and answers
`upgradePending`, and an immediate restart ends the recorded child before it can publish. The
replacement re-spawns that agent against the same target with a fresh staging directory, so nothing
from the killed turn is published but the run itself survives the restart.
`resetImplementation` cancels a run the same way and leaves `.omp/codebase` and the Discover skills
untouched because reset preserves `.omp`. Only one run exists at a time; a stopped or interrupted
run leaves the previous artifacts readable, and a later start uses a fresh staging directory.

### Remote targets for manual testing

When the dashboard serves a harness source checkout — `<REPO_DIR>/.devboard/package.json` names
`@dsdenes/devboard` and `<REPO_DIR>/.devboard/node_modules/@dsdenes/devboard` does not exist —
Discover's Overview offers one extra target: a public GitHub repository supplied as a
URL. An installed host renders no such control and both new commands are refused. The predicate
reads no repository name, remote, or other host fact.

The field accepts exactly `https://github.com/<owner>/<repo>`, with an optional trailing `/` and an
optional `.git` suffix. Owner and repository are 1–100 letters, digits, dots, underscores, or
hyphens, and the whole URL is at most 2048 bytes. `http://`, `git@github.com:`, `ssh://`, another
host, a port, user information, a query, a fragment, an empty or whitespace-only value, an empty
owner or repository, `.`, `..`, more than two path segments, and absolute or Windows path shapes are
refused with one `codebaseError` naming the reason; nothing is spawned and no directory is created.
Branch or ref selection, private repositories, and credentials are out of scope; any number of
public repositories may be retained.

The retained root is `<STATE_DIR>/discover-remote/` and must resolve inside `<REPO_DIR>`. It holds
one directory per discovered repository, named `<owner>~<repo>` in lowercase, and nothing else once
a run ends. The `~` cannot occur in either URL segment, so distinct `owner/repo` pairs — including
`a/b-c` and `a-b/c` — always get different directories. Each directory keeps the bytes the agents
published — `.omp/codebase/` and, once a skill agent published, `.omp/skills/` — beside
`project.json`, which records `url`,
`owner`, `repo`, and the ISO `completedAt` time, and beside `.checkout/`, the one clone that target
reuses for every run. A save still clones into a transient `.staging-<run-id>` directory beside the
projects, then moves that clone to `<owner>~<repo>/.checkout`; it is never discarded. A run reuses
the saved checkout instead of cloning again: it restores the checkout to the commit the save
recorded, removes files a stopped or failed run left behind, and copies the retained `.omp` trees
into it, so one agent's publication merges over the snapshot instead of replacing every other
slice, and installs the Discover command wrappers and prompt files the peer reads. Only a missing
or unrestorable checkout is cloned once more. While a clone runs it owns a claim at
`.runs/<staging-name>.json` naming its process, and the claim and the `.runs/` directory leave with
the staging clone.

A save broadcasts `codebaseState` with `cloning = { url }` before spawning anything, then runs
exactly one child: `git clone --depth 1 --single-branch --no-tags -- <url> .staging-<run-id>` with
the retained root as its working directory, `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=true`,
`NO_COLOR=1`, and a 300-second timeout. The timeout ends the clone even when a helper inherits
and holds the stderr pipe: the child's process group is killed, the staging checkout is removed,
and the next Discover command is accepted. On success the staging clone is moved to
`<owner>~<repo>/.checkout` and kept for every later run, and the saved target directory is created
or refreshed: its published `.omp/codebase` and `.omp/skills` are kept, `project.json` records the
URL and keeps the completion time a published run recorded (a newly saved target records the save
time), every card starts idle, the previous run's error and interrupted notice are cleared, and the
repository becomes the active scope. Saving the same URL again clones once more and replaces that
checkout, so a save is also how a stale checkout is refreshed. A save starts no
agent, no run, and no sequence. A malformed URL is refused before any clone, and a failed
clone reports exactly one `codebaseError` while the previously active scope and the saved-target
list stay unchanged. A failure raised after the HTTP answer window closed — a clone that fails
after its first `codebaseState` — is kept as the mode's notice and travels with the next
`/codebases/workspace` read, so the polling page shows the reason instead of silently returning
to the previous scope.

Every agent start, `Run all`, PR Style, PR Comment Knowledge, and the Glossary and skill pages use
the active target. A run reuses the saved `<owner>~<repo>/.checkout`, runs its slice or the
sequence against it, publishes into the checkout's `.omp`, copies the published tree
into `<owner>~<repo>/.omp`, rewrites `project.json` with the completion time, and keeps the
checkout for the next run. No run clones a repository whose checkout is present and readable, and
only a missing or damaged checkout is cloned once.
Every peer starts with `--no-skills`, so neither a clone's nor a host's `.omp/skills` are discovered
or loaded; each agent contract excludes every `.omp` path, and OMP's background description
compression of a foreign skill would otherwise log a warning the watchdog files. A failed clone or
a failed agent reports exactly one `codebaseError` and leaves the saved target's last publication
untouched.

With a remote target every Discover read and write uses the saved directory: the Overview,
staleness, warnings, skill saves and restores, glossary decisions, and the manifest all come from
`<owner>~<repo>/.omp`. Remote grounding evidence is stored in the glossary, so the saved snapshot
renders without the source tree. This checkout's `.omp/codebase` and `.omp/skills` stay
byte-identical, and a remote operation writes nothing outside `<STATE_DIR>/discover-remote/` apart
from the dashboard's own state file. Saving, switching, or clearing while a clone or a Discover run
is active is refused with one `codebaseError` and never cancels the live work; a second
`codebaseAgent`, `codebaseProject`, `saveDiscoverRemote`, `switchDiscoverRemote`,
`removeDiscoverRemote`, or `clearDiscoverRemote` while `cloning` is non-null is refused the same
way. A clone is never resumed.

Every saved target is listed, so the list holds exactly one entry per lowercased `owner/repo`:
saving the same repository again in any letter case, with a trailing slash, or with a `.git` suffix
updates that entry's URL and keeps its completion time; a newly saved target is listed first. A
target with no published results stays listed, because entering a target keeps whatever it
published. `codebaseState` carries this
list as `retained` (`{url, owner, repo, completedAt}[]`) and `target.checkout`, which is true only
while a run holds the active target's saved checkout.

Durable state stores the active target as URL, owner, and repository only. A replacement restores
it whenever `<owner>~<repo>` holds a readable `project.json`, without a clone or a new run and even
when it has no `.omp/codebase`; otherwise it starts on the host target, drops that one stored
target, keeps every other saved entry, and sends one `codebaseError` naming the missing project to
the next client. Startup removes every transient `.staging-*` directory and any leftover top-level
directory containing `.git` before a recorded run resumes; a saved target's `.checkout` survives,
so the resumed run reuses it. The one exception is a transient another live dashboard still
claims: two dashboards may serve the same repository with one `STATE_DIR`, and a starting dashboard
never deletes a checkout a running one owns. A restart during a remote run ends the recorded child
and keeps its saved target; the replacement reuses the project's checkout — the project the stored
run named, not whichever target is displayed — runs the interrupted agent, and replaces the
publication only on success. A stopped dashboard removes its own transient staging clone and claim;
the saved checkout stays.

The protocol adds `{ "type": "saveDiscoverRemote", "url": string }`,
`{ "type": "switchDiscoverRemote", "url": string }`,
`{ "type": "removeDiscoverRemote", "url": string }`, and `{ "type": "clearDiscoverRemote" }`. A
malformed payload, a missing or non-string `url`, and an unknown command receive the existing
unknown-command treatment and change nothing; an unknown or malformed URL in a switch or removal
receives one `codebaseError` naming it. `saveDiscoverRemote` clones the repository once, keeps that
clone as the target's checkout for every later run, saves it as the active scope, and starts no
discovery; `switchDiscoverRemote` changes the active target to a saved repository, deletes that
target's published `.omp/codebase` and `.omp/skills`, resets every card to idle, and renders an
empty UI without cloning, crawling, or network access; `removeDiscoverRemote` deletes exactly that
project's directory — its `.checkout` included — and its list entry, returning to the host target
when it was the active one; `clearDiscoverRemote` returns to the host target and keeps every
project, its checkout, and its bytes. All three are refused with one `codebaseError`, changing
nothing, while a clone or a Discover run is active or while the existing busy rules refuse
`clearDiscoverRemote`.

`codebaseState` keeps every existing field and adds `remoteAvailable`, `retained`, `target`
(`{ "kind": "host" }` or `{ "kind": "remote", "url", "owner", "repo", "checkout" }`), and
`cloning` (`{ "url" }` or `null`). `getCodebase` answers with the same snapshot, and a connecting
client still receives it before its own command replies.

Every Codebase page renders the same scope strip as its first region, above the project header
and the page body. The strip always names the active scope exactly once: the served checkout's
project or the saved target's URL. Only the Overview page offers the manual target, and only while
`remoteAvailable` is true, so every other Discover page is read-only: it names the scope in one
mono line and renders no scope list, URL field, `Save URL`, remove, or clear control. On the
Overview page the manual-target controls are one bordered scope list of 28px rows plus a save
form. The first row is the served checkout — the `Served checkout` word and the served project —
and its full-row button (`data-testid="discover-remote-clear"`) sends `clearDiscoverRemote` while
the target is remote; it takes the `Active` badge while the served checkout is the scope. Each
saved target follows newest first as a full-row button (`data-testid="discover-remote-switch"`,
carrying the URL in `data-url`) that sends one `switchDiscoverRemote`, with the URL in mono and an
`Active` badge on the current row, and a separate remove control
(`data-testid="discover-remote-remove"`, carrying the URL in `data-url`). The active row takes the
accent surface with a 2px accent inset edge; its button carries `aria-current="true"`. While a
saved target is active and listed, its row is the strip's only statement of the scope; otherwise
one mono scope line names it. The form holds an input (`data-testid="discover-remote-url"`)
labelled `GitHub repository URL` with the placeholder `https://github.com/owner/repo` and a
submit control (`data-testid="discover-remote-start"`) labelled `Save URL`. A source checkout
with nothing published still learns the gate: the server replays one `codebaseState` on connect
when `remoteAvailable` is true, even with no artifacts and no run. The submit control is disabled
while the socket is closed, `cloning` is non-null, a run is active, or `discoverState.busy` is set,
and its `title` names the reason; it is also disabled for empty or whitespace-only input and for
the active target's own URL. The field shows the active target's URL, so the scope you saved is
visible after a reload; a draft typed for another repository stays until you save, switch, or
clear. Submitting sends exactly one `saveDiscoverRemote` frame with the trimmed URL and starts no
discovery; pressing a saved row sends exactly one `switchDiscoverRemote` and starts nothing else;
removing sends exactly one `removeDiscoverRemote`; pressing the served row sends exactly one
`clearDiscoverRemote`. While a scope change is refused every row button and every remove control
carries `disabled` and the concrete reason in its `title`. Rendering the strip on load, reconnect,
mode switch, or page switch sends no frame. While cloning, every Discover page's strip shows the
cloning URL and the activity area shows no run; errors reach the Discover error and notification
surfaces only, where a failure is rendered as a loud red alert carrying git's own concrete reason
and exit status. The alert does not depend on the request that started the work still being open:
the next workspace read delivers it. A scope
change clears the previous run's local error, so entering a saved target shows its previously
published results rather than the last failure. Entering a saved target, and re-saving its URL,
keeps that target's published `.omp/codebase` and `.omp/skills`; only Remove deletes them.

`server/discover.test.ts` proves with the stub ACP peer and a fixture host under `.devboard/.tmp`
that each of the seven triggers sends exactly its own command and staging path, that a successful
single trigger publishes only its owned files and leaves every other byte identical, that a failed
or stopped trigger publishes nothing, that a host with no prior artifacts can publish any one
slice, that a contribution trigger without a forge corpus still publishes its git-derived facts,
that an invalid contribution slice publishes nothing, that Run all starts the seven in the stated
order and halts at the first failure without starting later agents, that a second start while one
runs is refused, and that neither stop nor a failure rewrites a published artifact.
`server/discover-contribution.test.ts` proves the contribution document validator accepts the
documented shape and refuses a missing owned file, a known fact without value or evidence, an
unknown fact with a value, an unmerged exemplar, a secret, an absolute path, and a malformed skill.
`server/agents/prompt.test.ts` proves the seven prompt snapshots carry bytes and no `editable`
field in both a source fixture and an installed fixture. Discover is verified by the Rust
workspace tests and the contract corpus: each card's read-only prompt bytes, all seven independent
triggers with a byte-level check of the fixture `.omp` tree, the contribution page's nine sections
and merged-only evidence, the contribution skill page, the forge-less unknown state, the
one-at-a-time refusal, Run all order and stop at the first seeded failure, the read-only skill
page, and the installed host's refusal of the removed save. The retired browser scenario is not
run.

`server/discover-remote.test.ts` proves retention after a successful sequence with the checkout
removed, restore and rendering without a clone, newest-first ordering and one entry per lowercased
`owner/repo`, switching with zero clone invocations across a restart, one clone and the seven agents on
re-discovery, unchanged bytes after a failed clone or agent, clear keeping every project, removal
of exactly one directory with a restart, busy refusals, the missing-retained-directory fallback, the
gate refusing every remote command without touching the retained root, a byte-identical host
`.omp`, and startup hygiene that keeps a live run's checkout when a second dashboard starts on the
same state directory. The client unit tests cover the retained render after restart, the
dropdown's two entries and selection, removal of one entry, and the gate-off host with no remote
control.

Operator smoke procedure, which needs network and a model endpoint and is therefore not a pass gate:

```bash
cd .devboard
ADRS_DIR=../adrs REPO_DIR=.. cargo run -p devboard -- serve
```

Open Discover, enter `https://github.com/octocat/Hello-World`, and press `Save URL`. Confirm the
cloning state, that no run starts, and that the saved target at
`.devboard/.tmp/discover-remote/octocat~hello-world/` holds `project.json` and no
`.omp/codebase`. Confirm the strip names `https://github.com/octocat/Hello-World` on the Overview,
Glossary, PR Style, PR Comment Knowledge, an agent page, a skill page, and Warnings, and that only
Overview renders a URL field or `Save URL`. Press `Crawl project`, and
confirm the completed sequence, the checkout gone, the target's `.omp/codebase` and `.omp/skills`
publication, and a skill save landing under the saved target.
Press `Clear`, confirm the served checkout's own results return. Restart the server, reload, and
confirm the saved target list survives. Save a second repository, switch between the two from the
dropdown, and confirm each entry shows the results it published (a newly saved one is empty) and
no clone appears before a run. Remove one entry
and confirm only its directory disappears. Hash `.omp` from the repository root before and after;
the two hashes match.

## The Release Train releases

One scheduled background family publishes every version: the Release Train (`release-train`).
It runs only in the harness source checkout: on a host project its entry stays listed, carries
`Release Train runs only in a harness source checkout; this project is a host project.`, and
starts no worker. A host project is deployed by Deploy on main instead.
A push to `main` releases nothing, and neither does an implementation or design agent.
`.gitea/workflows/devboard-release.yml` runs only on `workflow_dispatch`; the train is the only
component that dispatches it.

- The Release Train's worker runs on a 10-minute default cadence (1 through 1440 minutes).
- On each tick it fetches `origin/main` and its tags and runs one deterministic gate. A release
  tag counts when its peeled commit is an ancestor of the tip, or when that commit's parent is;
  the gate, `devboard publish`, and the source `versionState` call the one release-line helper,
  so a tag one release commit past the tip still moves the line. Unreleased means at least one
  non-merge commit after the newest counting tag; with no release tag, every non-merge commit is
  unreleased. Only merge commits release nothing. An unreadable remote, tag, or commit read
  records a failure and starts no agent.
- A dashboard that starts with the family enabled starts a worker again when the recorded worker
  pid is dead or its kernel start ticks differ, without an operator Start. A version drain ends
  the worker but leaves `enabled: true`, so the replacing dashboard starts one; only an explicit
  Stop clears the intent. A failed automatic start is journaled once per attempt and retried on a
  bounded backoff of at least 5 and at most 60 seconds.
- A run whose publish integrates an already-published release commit records the run as `failed`
  with that detail but leaves the worker `running` and `enabled`, so the next due tick re-gates
  without an operator Start.
- The gate starts exactly one `omp acp` release agent only for a non-empty range and hands it the
  whole range. At most one run exists per repository: a second worker of the same harness version
  refuses to start, and a cadence tick during an active run starts nothing.
- One run is bounded by silence, not by total runtime. Every frame the peer reports — a message
  chunk, a tool update, or a stderr line — pushes the bound out, so a release that compiles,
  rebuilds the client, runs the workspace suite, and waits for its workflow is never failed for
  taking longer than an hour. A peer that reports nothing for 60 minutes is closed and the run
  records `the release agent produced no output for 60 minutes`; a peer that reports progress
  forever still ends at a four-hour outer bound.
- A worker writes the shared state as a merge with a fresh read taken under the family's run
  lease, never as a whole-object overwrite of the snapshot it read at start. A takeover starts the
  newer version's worker while the drained one is still settling, so the two writers overlap by
  design: runs union by id, newest first and bounded, activity keeps every line both workers
  wrote, and the release, failure, and gate records come from whichever side is newer by their own
  timestamp. A release the draining worker just verified therefore survives the new worker's first
  tick.
- One run batches every non-merge commit since the newest tag into one release. `devboard
  publish` bumps the workspace version, commits and tags the released commit, and dispatches
  `.github/workflows/release.yml` for that tag. cargo-dist builds the six platform archives and the
  shell and PowerShell installers and publishes them to GitHub Releases; the same tag then carries
  a Gitea release holding `devboard-manifest.json` and the checksums. A rerun on the same commit
  leaves the existing GitHub assets and Gitea release untouched.
- A Gitea release or asset write answers a transient refusal — a busy database, recorded as HTTP
  500 `database is locked` — by reading back what the forge already holds inside a bounded budget:
  a release or asset the refused request committed is adopted, and only a write the forge does not
  hold is sent again. A refusal that outlives that budget is what the run reports.
- A failing workflow conclusion, a missing GitHub asset, a missing Gitea manifest, or a rejected
  derived version records the failure with its detail — a failing workflow names the job and the
  step that failed, so a cancelled run never hides its cause — ships nothing, and leaves the range
  unreleased. The next due tick starts a new run without operator action; a failed run is never
  recorded as released.
- Stop ends the peer before its publish finishes. That run settles as `stopped`, not as a failed
  release, and the page raises no error for it: the stop is the cause, and a release absent at that
  moment is its consequence. The record the stopped run keeps is the retry handle a tag the stop
  already pushed still needs, so a later tick verifies that release and records it once it ships. A
  peer that reported its publish failed, a publish error, or a bound that closed the peer keeps its
  failure.
- A tick that throws — an unreadable gate, a run-directory or request write that the state
  directory refuses, a lease that cannot be taken — settles like a failed run: the thrown detail
  reaches the shared failure and the worker's last error, the run it opened is closed, and the
  cadence moves a full interval ahead. A failed tick is never re-gated every second, and the page
  reports the error instead of the previous verdict.
- The worker verifies a run in three phases and names the one that failed with the version it
  applies to: `tag binding:` when no release tag names or contains the released commit, `GitHub
  assets:` when a platform archive or installer is missing, and `Gitea manifest:` when the release,
  its manifest, or a checksum is missing. A phase never reports another phase's wording.
- A publish that failed withdrew the tag it created, so the tag phase cannot judge that run: its
  failure detail names the publish error alone and never a `tag binding:` line the withdrawal
  itself produced. A GitHub or Gitea phase failure is still appended, because it names something
  the publish error did not.
- A retry of a recorded failure runs `devboard publish` again. When `main` has moved past the
  failed version's tag, publish releases the range at the current tip; the worker then verifies
  the release publish actually proved and records that version, so a superseded version is never
  re-reported as a failure after a successful release.

The release version is semver derived from Conventional Commits. The first release of this line
is `1.0.0` while the highest published release is still below it. Every later release takes the
newest release tag reachable from `HEAD` and advances it by the highest level in the non-merge
commits after that tag: a `!` before the colon or a `BREAKING CHANGE:`/`BREAKING-CHANGE:` footer
raises the major, otherwise a `feat` raises the minor, otherwise the patch is raised. A range with
no non-merge commit releases nothing.

Two rules keep the reported release honest. The step refreshes its release tags from `origin`
before it derives anything, and when the derived version is not newer than the forge's newest
published release — the checkout predates that tag — it re-derives the range from the release's
own commit, read from the local tag or from the forge's tag ref, so one run publishes the next
version instead of re-deriving the version already out. And a tag the step would report must name
`HEAD` or contain it: a tag at a commit that is neither is a refusal before the archive is built,
before the GitHub release is dispatched, and before a release record is reused, so a stale
checkout cannot report `release: v<version> is published` for a release that does not carry its
commit.

The release step refuses a range that contains a commit
whose subject is not `<type>[(<scope>)][!]: <description>`, with `<type>` one of
`feat fix docs style refactor perf test build ci chore revert` in lowercase, so a push made with
`--no-verify` cannot release.

The same grammar gates every push. `bun .devboard/hooks/install.ts` writes an executable
`pre-push` into the repository's shared hooks directory, so every worktree is gated without a
per-worktree step; the installer is idempotent, needs `--force` to replace a differing hook, and
refuses anything that is not the source harness at `<checkout>/.devboard`. A rejected push names
each offending `<sha> <subject>` and the rule it broke. Reword the commits with
`git commit --amend` or an interactive rebase and push again; never pass `--no-verify`.

A release is always the newest version: the Release Train derives it from the newest reachable
tag, so an out-of-order release publishes nothing. A runner that executes release jobs concurrently
must point `DEVBOARD_RELEASE_LOCK` at a path its jobs share; the release step serialises the
version bump, the tag push, and the Gitea manifest write through that lock, so the next job sees
the previous version before it chooses its tag. Without the variable the step assumes one release
at a time.

The Release Train's release agent fetches canonical `main` and runs `cargo run -p devboard --
publish` from the integration checkout. That path refuses a worktree, a branch other than `main`,
or a checkout ahead of or diverged from its canonical remote: an ahead checkout is re-read for
about five and a half minutes so a landing's in-flight push settles, and a divergence — each side
carrying a commit the other lacks — is refused at once, because no wait integrates it. It fetches
and fast-forwards `main` without discarding uncommitted work; rebuilds the client and refreshes the
embedded asset copy; derives the version from the commits after the newest reachable `v<version>`
tag; proves the configured Gitea credential may create the release, so a revoked or read-only token
fails before the version bump, the tag push, and the dispatch instead of leaving a released tag
with no manifest; bumps the workspace version, commits it, and pushes the commit and tag to Gitea;
a push that exits nonzero is verified from the refs the forge carries — the released tag's commit
and `main`, read through the API rather than the git transport whose answer was lost — so a forge
that accepted both refs and then failed to answer the push never fails a release that landed, while
a push the forge does not carry fails with the refusal git printed rather than the remote's first
progress line; dispatches `.github/workflows/release.yml` for that tag when it has no usable run and
waits for the run;
verifies every platform archive and installer on the GitHub release and the checksums on the Gitea
release; publishes `devboard-manifest.json` to that Gitea release; pushes the `github` mirror
remote's `main` and the release tags, then proves `main` is the published commit or a descendant
that still contains it; and reports every running dashboard's running and installed version. It
never restarts a dashboard and never writes into a host. `--wait-timeout N` bounds the workflow and
propagation wait (default 1800 seconds). A release that fails before its GitHub release exists
withdraws the tag the step created, in the checkout, on the origin, and on the `github` mirror, so
the failed range stays unreleased and the next tick releases the same version; a tag whose release
does exist is kept. That retry finds the version bump already committed on `main` and tags the
head it derived instead of committing an unchanged manifest. Its GitHub reads, its dispatch, and
its build-ref push use `GH_TOKEN` or `GITHUB_TOKEN` when either is set and otherwise the account
this harness resolves for the release repository — the identity `forge-auth check` reports for
it, never whichever account happens to be active in `gh`. Every other harness `gh` invocation
resolves its repository the same way, so an operator with several accounts does not depend on
which one is active. No other prompt, worker, or operator invokes it; the implementing agent
closes its issue after the push proof, and the Design System pushes its documentation commit and
reports.

Installed dashboards update themselves: each reads the Gitea release manifest at startup and every
60,000 ms (`DEVBOARD_UPDATE_INTERVAL_MS` overrides it), selects the artifact for its platform,
verifies the manifest's SHA-256, installs it beside the running binary, and replaces itself
without an operator click. Every connected page receives `serverRestarting`, waits for the
replacement, and reloads once. The running process never restarts itself on a canonical source
checkout, where the harness is a source tree rather than an installed artifact. After the binary
is in place it syncs `.omp/commands`, `.omp/extensions`, `.omp/skills/devboard-*`, and
`AGENTS.md` from the released artifact before the check reports the install, leaving every
unmarked host file untouched. The client is embedded in the binary, so a replacement changes both
the served client and the server at once; an open page keeps the bytes it started with until it
reloads. A failed download, checksum, authentication, or install leaves the previous binary and
the running server intact. A Gitea instance that is unreachable or serves an unreadable release
description is journaled once per attempt and retried with exponential backoff
(`DEVBOARD_UPDATE_BACKOFF_MAX_MS` caps it); it never records the range as released.

The desktop launcher installs the selected release binary over
`.devboard/target/release/devboard` by staging beside it and renaming atomically: a process that
executes the canonical path keeps its inode, so the upgrade never fails with `Text file busy`, and
a failed copy leaves the canonical bytes unchanged and removes the staged file.
`versionState` reports `running`, `installed`, `latest`, and `stale`. A newer installed version
replaces the running server without a click and reloads every connected page. When a replacement
cannot start, the running version keeps serving, `versionState.replacement` carries both versions
and the failure, the journal records it, and the reload control retries the launcher; the control
is absent on the normal path. A dashboard serving the canonical source checkout reads neither side
from the installed manifest: it reports the newest release tag on its `HEAD` line, counting a tag
whose commit or whose commit's parent is on the line, on both sides. That keeps `running` and
`installed` equal at a one-past tag, so an unreleased commit on top never changes the number and an
unpacked checkout never claims `0.1.0`. After `cargo run -p devboard -- publish` the source
checkout's `running` is the version that tag just published.

|Variable|Default|Purpose|
|---|---|---|
|`HOST`|`127.0.0.1`|Listen address.|
|`PORT`|`8080`|Listen port.|
|`DEVBOARD_ALLOWED_HOSTS`|unset|Comma-separated extra hostnames the dashboard serves in a Host header. A wildcard bind (`0.0.0.0` or `::`) serves only loopback aliases unless names are listed; a reverse proxy's public name belongs here.|
|`ADRS_DIR`|`/repo/adrs`|Directory holding the ADR files.|
|`REPO_DIR`|parent of `ADRS_DIR`|Agent working directory and default goal location. The derived default follows the ADR directory a serve flag leaves in force, so `--adrs-dir <repo>/adrs` without `REPO_DIR` or `--repo-dir` serves `<repo>`; a supplied `REPO_DIR` or `--repo-dir` stays authoritative.|
|`GOAL_FILE`|`<REPO_DIR>/GOAL.md`|Goal document read on load, written by goal creation, and replaced on save. Preparation reads this path and names it in the `/prepare-skills` it starts. Derived from the repository directory in force after the serve flags when unset.|
|`STATIC_DIR`|unset|Client directory to serve; unset serves the client embedded in the binary.|
|`AGENT_COMMAND`|`omp acp`|ACP peer command, split on whitespace. `devboard acp-stub` is a deterministic substitute for tests and local verification.|
|`STATE_DIR`|`<REPO_DIR>/.devboard/.tmp`|State and journal directory, the host prefix in both the launcher and the MCP server and never the replaceable package tree. An in-repo path survives a reset and is excluded from its commit; the repository root is refused.|
|`DEVBOARD_OPENCODE_GO_USAGE_BASE_URL`|`https://opencode.ai/zen/go`|OpenCode Go usage base; overridden by tests and offline verification.|
|`DEVBOARD_OPENROUTER_USAGE_BASE_URL`|`https://openrouter.ai/api`|OpenRouter usage base; overridden by tests and offline verification.|
|`DEVBOARD_MCP_OPTIMIZER_SYNTHESIS_STUB`|unset|JSON file answering every MCP optimizer synthesis call; verification only, never a peer.|
|`DEVBOARD_UPDATE_INTERVAL_MS`|`60000`|Automatic update check interval.|
|`DEVBOARD_ISSUES_SYNC_INTERVAL_MS`|`30000`|How often a connected dashboard re-reads the origin's open issues for the Open issues list; at least 1000. Independent of the Issues worker.|
|`DEVBOARD_UPDATE_BACKOFF_MAX_MS`|`3600000`|Ceiling for the exponential retry delay after a failed check or install.|
|`DEVBOARD_RELEASE_DIR`|unset|Local release directory for offline verification; unset reads the newest Gitea release over the public HTTP API.|
|`DEVBOARD_RELEASE_LOCK`|unset|Lock path shared by a runner's jobs; the release step serialises its version bump, tag push, and Gitea manifest write through it. Set it when one runner executes releases concurrently.|
|`DEVBOARD_GITEA_URL` / `GITEA_URL`|unset|Gitea HTTP origin; an HTTP(S) `origin` remote supplies it when unset, and a source-checkout dashboard discovers a local SSH Gitea listener. Installed hosts never probe.|
|`GITEA_TOKEN`|unset|Gitea credential for issue, PR, scout, and watchdog writes; public reads need none.|

## Deploy on main

Deploy on main (`deploy-on-main`) deploys the served host project whenever the served checkout's
`main` advances. It runs only on host projects: in the harness source checkout its entry stays
listed, carries `Deploy on main runs only on host projects; this project is the harness source
checkout.`, and starts no worker. The two gates are the project-kind gates described under
Background agents.

- Push-triggered, never scheduled: the descriptor has no cadence field at all, the page renders no
  `agent-cadence` or `agent-save-cadence`, and a settings write carrying `intervalMinutes` is
  refused with an error whose text names the family as push-triggered. The filing-limit fields
  stay.
- The operator's Start is durable: a dashboard that starts with the family enabled and confirmed
  starts its worker again when the recorded worker is dead, and a live worker of an older version
  is drained and replaced. Only an explicit Stop clears it.
- One coalesced run per advance: the worker watches the served checkout's `main` and the durable
  integrated tip a landing recorded under `<STATE_DIR>/landing/`. A dirty integration checkout
  that keeps uncommitted work moves no ref when a landing publishes, so `devboard land` records
  the landed commit there; the worker deploys that commit instead of the stale local branch. Every
  advance it observes becomes at most one run at the newest commit, and the record is read
  without the checkout's branch ref. An advance that arrives before the live run ends is folded
  into the next run after it; the family never queues one run per commit and never runs two peers
  for one repository.
- A recorded tip survives a worker and dashboard restart: a start deploys a recorded commit no run
  has handled, a recorded tip with a successful run is not repeated, and an interrupted run is
  settled as failed and retried once. A recorded tip the deploy worktree cannot fast-forward to
  (a replacement that is not a descendant) settles one run as failed with the concrete cause and
  repeats nothing. The snapshot reports a recorded tip with no run as `pending` and a failed run's
  detail as `error`.
- The worker refreshes a fast-forward-only worktree at `<served checkout>/.worktree/deploy-main`
  to the triggering commit before the peer starts. It never edits the served checkout, moves
  `main`, force-updates a ref, or rewrites history.
- A run a dead worker left `running` is settled as failed at the next start, and its advance is
  retried once. The worktree only moves forward, so an advance it has already passed is not
  retried: a later run fast-forwarded over that commit and deployed the tree holding it, so no
  run starts and no descendant failure is recorded.
- One `omp acp` peer per run, started as `/background-agent-deploy-on-main <run-dir>` with its
  working directory in the deploy worktree. The run directory is
  `<STATE_DIR>/deploy-on-main/runs/<run-id>/`, and its `request.json` carries `format`, `runId`,
  `commit` (the full triggering sha), `servedCheckout`, `deployWorktree`, `instructionsFile`, and
  `instructions` (the extracted deploy-instructions section). The peer inherits
  `DEVBOARD_DEPLOY_RUN_DIR`, `REPO_DIR` naming the served checkout, and `STATE_DIR`.
- The prompt is `.devboard/prompts/deploy-on-main.md`, and the host project's root `AGENTS.md`
  owns the deploy: the peer reads that file and executes exactly the deploy instructions it finds
  from the deploy worktree. The worker's `instructions` excerpt is authoritative, so a host that
  changes its file and a run that read the older bytes never disagree about the steps.
- When the host `AGENTS.md` has no deploy instructions, the peer writes
  `{"ok":false,"skipped":true,"detail":"…"}` and the worker records the run as skipped, never as a
  failure and never as a deployment.
- The peer writes only `<run-dir>/result.json` plus what the host's own instructions write. It
  never edits the served checkout, moves `main`, force-updates a ref, kills or relaunches the
  dashboard, or runs a release; the Release Train owns releases. The worker settles the run as
  `succeeded`, `failed`, or `skipped`; the peer never writes run history.

## Self-hosted runner

The release workflow's only job runs on an `act_runner` registered to one machine and selected by
the `host` label the runner advertises. A machine that lacks the label never picks up the job, and
the job never falls back to a hosted runner. The registration is a one-time operator procedure
against the canonical Gitea instance at `http://localhost:3001`; substitute the repository
(`<owner>/<repo>`), the dedicated account (`<user>`), its home directory (`<home>`), and the
runner name (`<runner-name>`) everywhere they appear.

The account is separate from every human account and holds no group that grants privilege — not
`sudo`, `docker`, or `adm` — because the runner executes repository code and every secret the
workflow is given.

```bash
sudo useradd --create-home --shell /bin/bash --user-group <user>
sudo passwd --lock <user>
sudo install -d -m 700 -o <user> -g <user> <home>
sudo install -d -m 755 -o <user> -g <user> <home>/actions-runner
```

Download the official runner release and unpack it into that directory as `<user>`. The machine
needs `git`, `curl`, and `tar`; everything else the workflow uses is installed by its `uses:`
steps into the runner's own tool cache.

```bash
VERSION=$(gh api repos/actions/runner/releases/latest --jq '.tag_name | ltrimstr("v")')
sudo -u <user> curl -fsSL -o <home>/actions-runner/runner.tar.gz \
  "https://github.com/actions/runner/releases/download/v$VERSION/actions-runner-linux-x64-$VERSION.tar.gz"
sudo -u <user> tar -xzf <home>/actions-runner/runner.tar.gz -C <home>/actions-runner
sudo -u <user> rm <home>/actions-runner/runner.tar.gz
```

Register with a registration token minted for the repository. The token is valid for one hour;
never write it into a file, a commit, or a log.

```bash
TOKEN=$(gh api -X POST repos/<owner>/<repo>/actions/runners/registration-token --jq .token)
sudo -u <user> -- bash -c "cd <home>/actions-runner && ./config.sh \
  --url https://github.com/<owner>/<repo> --token $TOKEN \
  --name <runner-name> --labels devboard --work _work --unattended"
```

`--labels devboard` adds to the automatic labels rather than replacing them, `--work _work` keeps
checkouts under `<home>/actions-runner/_work`, and `--unattended` keeps the setup non-interactive.
Install the runner as a system service owned by `<user>`, so it starts at boot and restarts after
a failure without an operator session:

```bash
sudo bash -c "cd <home>/actions-runner && ./svc.sh install <user>"
sudo systemctl enable --now actions.runner.<owner>-<repo>.<runner-name>.service
systemctl status actions.runner.<owner>-<repo>.<runner-name>.service
```

Verify the registration from any machine whose `gh` is authenticated against the repository; the
runner must be `online`, idle, and carry exactly the four labels the job asks for:

```bash
gh api repos/<owner>/<repo>/actions/runners \
  --jq '.runners[] | {name, status, busy, labels: [.labels[].name]}'
```

Because the service restarts on failure and at boot, `systemctl is-active` and `systemctl
is-enabled` are the ongoing health check; a restart of the unit must return `status` to `online`
within two minutes. The job's own checkouts stay in `<home>/actions-runner/_work/<repo>/<repo>`
and are readable evidence that a run executed here.

To remove the runner, stop the service before deregistering, then delete the account:

```bash
sudo bash -c "cd <home>/actions-runner && ./svc.sh uninstall"
TOKEN=$(gh api -X POST repos/<owner>/<repo>/actions/runners/remove-token --jq .token)
sudo -u <user> -- bash -c "cd <home>/actions-runner && ./config.sh remove --token $TOKEN"
sudo userdel --remove <user>
```

## Background agents

Auto Scout, Watchdog, Design System, Dead Code, MCP optimizer, API Standards, and Single
Responsibility are the seven continuous instances of one background-agent contract; the Release
Train is an eighth descriptor of the same shape, and Deploy on main is a ninth with no cadence: it
is push-triggered and gated to host projects. A typed registry in `server/agents/registry.ts`
declares each descriptor's id, label, description, scope, lifecycle vocabulary, cadence field and
defaults, nullable limits schema, start/stop commands, issue projection, detail panel, and prompt
source. The shared page, the shared filed-issues table, and the Devboard sidebar are built from
that registry; adding a further continuous agent means writing its engine, its adapter, and one
registry entry. The shared page, sidebar, and issue table have no agent-id branch: a synthetic
further descriptor projects and validates unchanged.

Every continuous agent publishes the same lifecycle: `stopped`, `starting`, `running`,
`stopping`, `failed`.
`starting` appears before a spawned worker exists, `running` once its state is readable, and
`stopping` from the moment Stop is accepted until the worker exits. A Start answers before its
worker exists: the server publishes the `starting` snapshot, naming the run that Start is
creating, and the socket writes it while the worker is still being spawned and the preflight is
still pending. The spawn — the provider environment the dashboard generates and the detached fork
of a resident dashboard — runs beside that answer, so a slow fork never holds the control's busy
word. A start that neither spawns a worker nor refuses within its preflight bound plus the
preflight and abandonment graces is reset to `stopped` with `the <agent> start did not finish;
press Start to retry.`, so a command whose answer was lost never leaves the agent starting; a
worker that attaches ends `starting` on the next snapshot, whatever preview the page is still
showing. A stopped agent is never
restarted by a dashboard restart, a page open, or a tab restore. A live worker owned by another
dashboard's `STATE_DIR` reads `running` with `owned: false`; that dashboard cannot Stop it, and
Start is a no-op whose answer carries a `notice`. Every Start that spawns nothing still answers
with a changed snapshot whose `notice` names the reason — `Start did nothing: …` for a foreign
worker, an already-running worker, or a family already starting — so the control leaves
`Starting…` on that frame instead of waiting for its ceiling. The page renders no `notice` line:
a `Filed …` notice is the notification path's, and the reason a foreign worker's Start spawned
nothing lives in the snapshot alone. The Release Train answers the same way, and its Start spawns
no second worker. `agent-start` is
disabled while the lifecycle reads `starting`, so an in-flight start is never dispatched twice.
Provider usage never sits on this path: a Start resolves its provider from the cached usage report,
and the dashboard refreshes a stale report on its own 60-second background tick.

All background-agent pages share `data-testid="agent-page"` and `data-agent`, the header
`agent-header`, the lifecycle badge `agent-lifecycle`, `agent-sync-at`, exactly one of
`agent-start`/`agent-stop`,
`agent-cadence`, `agent-last-run`, `agent-next-run`, `agent-save-cadence`, `agent-limit-hour`,
`agent-limit-pending`, `agent-save-limits`, `agent-issues-count`, `agent-issues`, and the pinned
`agent-activity-bar`. A family gated off on this project renders no `agent-start` or `agent-stop`
and one `agent-gate` line with `role="status"` carrying its reason. No shared page renders a
separate detail panel. Alerts use one position:
`agent-error` and `agent-sync-error`, each with `role="alert"`. A settings refusal is the one
exception: `agent-settings-error` carries `role="alert"` inside the settings group that owns the
invalid field, beside the fields it names.
Start/Stop is the only filled primary control.
The header row carries the page identity, the lifecycle badge, the last-read clock, and
Start/Stop. Its settings footer is one band `role="group"` named `Cadence and filing limits` with
two visible `overline` groups 24px apart, each with 10px column and 6px row gaps: `Cadence` holds
the Every field, the last-run and next-run clocks, and the secondary `Save cadence`; `Filing
limits` holds Per hour, Open issues, and the secondary `Save limits`. Each group wraps as a unit,
so a field never separates from its save control. Either save validates all three fields and
sends one settings command. The Devboard sidebar has two groups in order: `Background agents`
(`data-testid="sidebar-background-agents"`, heading `Background agents`, entries
`open-devboard-scout`, `open-devboard-watchdog`, `open-devboard-design`,
`open-devboard-dead-code`, `open-devboard-mcp-optimizer`, `open-devboard-api-standards`,
`open-devboard-single-responsibility`, then
`open-devboard-release-train`, then `open-devboard-deploy-on-main`, badges `agent-state-<id>`,
counts `agent-count-<id>`), and
`Devboard sections` (the `devboard-tab` MCP tools, Skills, Complexity, and Resources entries). The
Issues sidebar carries no Background agents group. `agent-count-<id>` is the number of rows in that
agent's filed-issues table, equal to `agent-issues-count`; it never counts findings still waiting in
the pending-filing queue.

### Project gates

Two background families are project-kind specific, and the same verdict gates the sidebar entry,
the agent page, a Start, and the `devboard worker <family>` command. The served checkout is the
harness source checkout when its `.devboard/` carries the source manifest (`package.json` naming
`@dsdenes/devboard`) and no installed prefix (`<checkout>/.devboard/bin/devboard`); every other
checkout is a host project, whether it carries an installed harness or none.

|Family|Runs on|Gated-off reason on the other kind|
|---|---|---|
|`release-train`|harness source checkout|`Release Train runs only in a harness source checkout; this project is a host project.`|
|`deploy-on-main`|host project|`Deploy on main runs only on host projects; this project is the harness source checkout.`|

A gated-off family stays listed and clickable: its sidebar entry carries `aria-disabled="true"`,
the reason as `title` and as text in `agent-gate-<id>`, and its page renders the reason in
`agent-gate` with `role="status"` and no Start or Stop control. A gated-on family renders no gate,
its Start as usual, and its settings group. The gate is recomputed from the served checkout on
every agent read, so it follows the checkout the dashboard serves rather than a value captured at
start. A Start or a worker command for a gated-off family is refused with the same reason, so no
path starts a family on the wrong project kind.

### Periodic forge reads

All eight filed-issues tables — Auto Scout, Watchdog, Design System, Dead Code, MCP optimizer,
API Standards, Single Responsibility, and Consistent Naming — obtain, age, and fail their issue
state through one shared read
(`server/agents/forge-state.ts`) that names, for
each row it lists, the issue's current forge state and its shipping release. The read runs in
the dashboard and never depends on the agent's worker: a stopped agent's table reflects a
closure in the origin forge within one interval, with no Start, no worker restart, no browser
reload, and no reconnect. An open issue reads `pending` and a closed one reads `implemented`.
A row filed through another forge is answered as `unreadable`: the Gitea reader cannot read it,
so the row stays listed with `unknown` in the State cell, claims no version, and a successful
read never removes it. Only a row the reader actually asked its own forge about is dropped when
the answer omits it. A closed issue whose shipping release cannot be resolved still reads
`implemented` with `—` in the Shipped cell and stays listed. Release metadata is best effort: a
release read that fails, times out, or returns no releases never blocks the issue read, and no row
is marked `unknown` or dropped because of it. An empty release list is never evidence that an
issue is unshipped; the row keeps `implemented`, no version, and no error. A release failure is
recorded only as a notice or activity line, never as the table's sync error. A successful read is authoritative
for its rows: a filed issue the answer no longer names leaves the table on the next publish, and
`agent-issues-count` and the sidebar `agent-count-<id>` count exactly the rendered rows.

While at least one dashboard client is connected, each table is read at most once every 60
seconds, and one read per table is in flight at a time. Opening a page whose last read is older
than 60 seconds starts exactly one read immediately; repeated opens inside the interval start
none. With no client connected the dashboard makes no read for these tables. The read only
reads: it starts no worker, writes no worker state, and runs no agent turn. A resolved fact is
cached: a row already `implemented` is never asked about again, and the next cycle requests only
the URLs still `pending` or unreadable. One read batches every pending URL
for its table, so the release list is read at most once per cycle, under its own deadline, and a
failed or hanging release list is dropped rather than delaying the issue facts. A dashboard restart seeds the
cache from the worker states it already persisted, so a restart re-reads only the unresolved
rows instead of the whole history. The Issues Open list keeps its own reader and its own
30-second cadence.

All four periodic reads share one failure policy. A transport failure — a timeout, a refused or
reset connection, a 5xx answer, or an unclassified error — keeps the last known filed rows, the
last successful read time in `agent-sync-at`, and the lifecycle. The page reads `stale` with no
`agent-sync-error`, and the read is retried automatically after 1, 2, 4, and 8 seconds, measured
from the end of the previous attempt, with at most one read in flight per agent. The initial
attempt plus those four retries is five attempts; the fifth consecutive transport failure moves
the page to `error` with that attempt's reason in `agent-sync-error`, and later attempts follow
the normal 60-second cadence rather than another immediate retry. A successful read at any point
in the schedule clears the failures and advances the last-read time. A transport reason names the
HTTP method, the API path, and the bound a timeout expired against — for example
`GET /repos/<owner>/<name>/issues failed: the request timed out after 30000 ms` — so the reason
identifies the request that failed instead of repeating the transport's bare phrase.

A permanent failure — unusable credentials, a missing repository, an answer that is not the
expected JSON, or missing forge configuration — and a rate-limited answer (a primary or secondary
limit, abuse detection, or HTTP 429) surface on the first attempt without a retry. A rate limit
still never raises `agent-error`. Forge writes, Start and Stop preflights, agent turns, and user
commands are never retried as operations: a failed Start or Stop is a new operator action, not a
scheduled attempt.

A Start preflight's Gitea read is the one exception inside an operation. It runs through the
shared Gitea client and spends this same 1, 2, 4, and 8 second schedule while the preflight's
20-second deadline lasts, so a fast transient refusal — a locked access-token table's `HTTP 401`,
a `5xx`, or a reset connection — earns another attempt instead of refusing Start. The repository
read and the label read share that policy, so a label read that stalls never reports a bare
transport error on the Start card. A read that stalls reports the request it was making, for
example `GET /repos/<owner>/<name>/labels?limit=50&page=1 failed: the request timed out after
17175 ms`, and Start answers a bounded refusal that names the stalled read — the repository, or
the labels — as unreadable before Start's deadline; only a permanent answer is reported as a
missing prerequisite. A forge request starts only while the preflight's remaining budget carries
a window worth spending: the time left, short of a 250 ms margin, at least two seconds. A step
the earlier ones left below that floor refuses in its own name with the window it had — for
example `reading the Gitea labels did not finish within 533 ms; press Start to retry.` — so a
spent budget never reports a sub-second request timeout the forge had no chance to answer, and a
label create is never sent on a window its caller would abandon. A refusal that names a step
which ran out of time is latency, not a fault: the request was still in flight against a forge
that is slow, not broken, and the next Start runs the same preflight again. It is published as
the family's `notice`, so the card states why Start spawned nothing, and never as its
`startError`; the command's answer carries no error frame either, because the page turns that
frame into an error notification and files a board issue for it — more load for the forge
already behind. That rule covers every family whose Start preflight reads the forge: Auto Scout
and the other repo families, Watchdog, and MCP optimizer. A refusal that names a missing
prerequisite, a refused credential, or a rejected answer keeps `startError` and renders
`agent-error`.

A Gitea `HTTP 401` carrying `invalid username, password or token` is the one refusal that is
retried. Gitea answers that exact body when its own token store could not be read — a locked or
slow access-token table under load — as well as for a token it does not accept, so one refusal
proves nothing about the credential. The read spends the same 1, 2, 4, and 8 second schedule and
reports the refusal only when the fifth consecutive attempt is refused too. A GitHub or GitLab
401 stays a credential verdict on the first attempt.

### Transport

Browser-to-backend state and controls use the REST API. The page polls `GET /agents` and
`GET /agents/{id}` and performs `POST /agents/{id}/refreshes`, `POST /agents/{id}/runs`,
`DELETE /agents/{id}/runs`, `PUT /agents/{id}/settings`, `DELETE /agents/{id}/timer`, and
`GET /agents/{id}/prompt`. The workspace representation carries `agentsState` (all agents),
`agentState` (one), and `agentPromptState` (one agent's prompt section), streams each
activity-panel agent's activity as `agentActivity` with its agent id, and refuses an unknown id
with an error naming it before spawning anything.
A page open asks for exactly one fresh read: `POST /agents/{id}/refreshes` is sent once as the
agent page is shown — its workspace on screen in a visible document — and once more only when that
page switches to another agent, its workspace is shown again, or a connection that was still
connecting opens. A page the operator cannot see sends nothing: a page left behind a shown mode
issues no refresh, and a page in a hidden document keeps its read until the document is visible,
so the browser's deferred rendering and throttled timers never measure the page's own first paint.
A pushed frame or any later store update never sends it again. The
command answers the current `agentState` with HTTP 202 whether or not it starts a refresh. The
server coalesces a repeat per family inside `SYNC_REQUEST_MIN_INTERVAL_MS` (5,000 ms): a repeat
inside the interval starts no worker refresh and no forge read, and a request past the interval
starts the next one.
A Start answers its `starting` snapshot before the preflight. That answer restates the projection
the poll already published and replaces only the facts the command changed — an in-flight start,
the run identity the spawn named, its notice, and its error — so `POST /agents/{id}/runs` never
reads a family's state tree, and neither the preview frame nor the frame after the spawn pays for
one. A Stop answers the same way: it restates the polled projection with lifecycle `stopping` and
a null `runId`, so `DELETE /agents/{id}/runs` never reads a family's state tree or the cap's
slots either, and the stop proof publishes the worker's own draining state on the next tick.
The 1000 ms poll fingerprints each family's durable state, reads the cap's live slots once
for every family, and serializes a snapshot only after either changes; an idle dashboard
rebroadcasts nothing. Every family snapshot carries `peers`, the live governed slots whose starter
is the family's label. A family between cadence ticks reads lifecycle `running` while `peers` is
zero, so the agent page states that count beside the state and a running worker holding no peer is
visibly idle rather than looking like it holds the cap. A `GET /agents` read is answered
from the same current snapshots and does not wait for a provider or a worker. Only the connect
replay defers the poll, inside its one-second settle window; a read never does, because a running
family's page polls that read every second and a deferred poll would freeze the snapshot the read
answers with.
A REST reply carries only the frames the command's own task wrote. A request handle joins the
client map so a mutation can answer through a broadcast, but its fan-out is attributed to that
task: a worker's activity line or the poll's republished snapshot reaches every durable page and
never the request in flight, so it neither joins a reply nor extends the 250 ms window the reply
waits behind. A long action therefore answers its first frames inside the 1000 ms budget and the
page reads the rest from its poll.
`scoutState`, `scoutActivity`, `startScout`, `stopScout`, `setScoutLimits`, and
`GET /api/watchdog` are gone. The footer indicator still reads
the same Watchdog snapshot through the agent store.

### Prompt

Directly below `agent-header`, before the alert region and `agent-main`, every background-agent
page renders one prompt section `data-testid="agent-prompt"`. It is a `<details>` disclosure:
closed on every page load, its summary (`agent-prompt-summary`) carrying `Prompt`, the prompt
file path as a mono code chip when the descriptor names one, and a chevron, with all of its
content (`agent-prompt-body`) hidden until the operator opens it. A reload, tab restore, or
reconnect renders it closed again; opening it changes no file and no agent state. Inside the
scrolling agent column the disclosure never shrinks below its own content, so the summary keeps
its full height while closed and an open body stays inside the disclosure rather than being
clipped; the column scrolls when the page does not fit.

Auto Scout, Design System, and Dead Code read the effective prompt file their worker command
opens: `.devboard/prompts/scout-recommendations.md`, `.devboard/prompts/design-system.md`, and
`.devboard/prompts/dead-code-removal.md`. The bytes
are shown complete in the scrollable monospace region `data-testid="agent-prompt-text"`, and are
identical in a harness source checkout and an installed host. The Watchdog section contains
`agent-prompt-absent`, naming that Watchdog runs no editable prompt; its deduplication turn is
assembled from `prompts/watchdog-dedup.md` at run time. MCP optimizer renders its generated
synthesis template instead, described below. Neither renders `agent-prompt-text`.

Every prompt file and every prompt assembled in code begins its body with a `## Manifesto` section
whose first sentence names the agent's goal and the observable result it produces, and no prompt
body opens with a backticked or bare slash-command invocation of itself. The flow prompts describe
the complete flow and act through the Devboard MCP tools; no prompt asks for a JSON, JSON-lines, or
staged answer document for deterministic code to parse or correct.

The MCP optimizer section contains the one synthesis prompt template: exactly one
`agent-prompt-template` element whose `agent-prompt-template-text` is the complete template in a
scrollable monospace region. It is the same text every MCP optimizer synthesis call sends,
rendered from one shared source: the manifesto, every section heading, every `Rules:` bullet, and
the limits are character-for-character the synthesis prompt's fixed lines. The `Family:`,
`Fragments (recorded shell-form evidence, never syntax to copy):`, and
`Excerpts (recorded failures, never syntax to copy):` sections hold the literal placeholders
`<family>`, `<fragments>`, and `<excerpts>`, so no family key, session, excerpt, or command
occurrence is named and there is no per-family or per-kind copy. The live sections carry no
snapshot: `MCP catalog (route and session-tool binding per tool):` is every catalog tool as
`{route, binding, title}` in catalog order plus every `covers` entry, so each name carries its
mounted `xd://` route and its `await tool.<mount>(args)` binding, `Command allowlist:` is
`JSON.stringify(allowlist, null, 2)` for the allowlist in `<STATE_DIR>/coach/settings.json` read
on every connect, and `Open MCP optimizer issues:` is the dashboard's own open-issue read
filtered to issues whose title starts with `[mcp-optimizer]` or whose body contains `family:`, as
`{number, title, url}` objects sorted by number. A successful read with no such issue shows `[]`;
before any successful read the section states that the open MCP optimizer issues could not be
read. The template is read-only in an installed host and in a harness source checkout: it renders
no editor, Save, Reset, or chat control, opening, closing, restoring, or reloading it writes no
file and starts or stops no agent.

No page renders `agent-prompt-editor`, `agent-prompt-save`, `agent-prompt-chat`,
`agent-prompt-chat-log`, `agent-prompt-message`, `agent-prompt-send`, `agent-prompt-chat-error`,
`agent-prompt-notice`, or a reset control, and no prompt payload carries an `editable` field. A
prompt read failure shows `agent-prompt-error` and leaves the bytes empty. Prompts change only
through an agent or a direct file edit, never through the dashboard.

### Cadence and limits

Deploy on main has no cadence: its descriptor has no interval, its page renders no `agent-cadence`
or `agent-save-cadence`, and a settings write that carries `intervalMinutes` is refused with an
error naming the family as push-triggered. Its filing limits are edited like every other family's.

`agent-cadence` accepts an integer from 1 through 1440 minutes. `agent-limit-hour` and
`agent-limit-pending` are empty (unlimited) or an integer from 1 through 100; an empty field never
renders as `0`. Both limit fields are text inputs carrying a numeric keyboard hint, so the raw
text the operator typed is the model: a field holding `-`, `+`, `.`, `e`, or any other non-integer
is refused, and only a field left visibly empty sends `null`. One `agent-save-cadence` or
`agent-save-limits` click validates all three fields and persists them in one atomic settings
write; a running worker applies the whole change without
restart. An invalid field sends nothing: `agent-settings-error` names the rule, and the control
stays at its resting label instead of waiting for an answer the server was never asked for. The
worker merges a cadence command into the settings it reads at apply time and writes
only `intervalMinutes`, `maxPerHour`, and `maxPending`, so a save made after its last read keeps
the allowlist and the per-cycle cap. Auto Scout defaults to 1 minute and never starts a scan
sooner than the interval after the previous scan start; Watchdog defaults to 10 minutes, starts
its first cycle immediately on Start, and uses the interval as its evidence window; Design
System and Dead Code default to 60 minutes and never start a cycle sooner than that interval
after the previous cycle start. `agent-last-run` and `agent-next-run` show both.

Auto Scout, Design System, and Dead Code default to 10 per rolling hour and 5 open; Watchdog
defaults to both empty. The persisted values survive reload and restart and apply to a running worker. Auto Scout
keeps its rolling-hour and open-issue enforcement. Watchdog files at most the hourly cap of new
issues and at most the pending cap of its own open issues, counts open
state from the last successful projection (`projection.json`) — a `pending` row and an
`unreadable` one, which another forge serves and this dashboard cannot prove closed, both count
as open — keeps excess fingerprints in
`pendingFiling` instead of dropping them, files nothing new while a cap is set and the projection
is not `ok`, and never caps comments. With both caps empty its cycle behaves exactly as before.

### Filed issues

Every background-agent page that files issues renders one `agent-issues` table with columns
Title, Category, Filed, State, Shipped.
Rows are `agent-issue` with `data-url`, `data-state`, and `data-version`, sorted by `createdAt`
descending and then URL ascending. Cells are `agent-issue-title` (an anchor),
`agent-issue-category`, `agent-issue-filed` (a `<time>`), `agent-issue-state`
(`pending`/`implemented`/`unknown`), and `agent-issue-version` (`—` when absent). With no rows,
`agent-issues-empty` renders the same inbox composition on every page, naming the agent.
`agent-issues-count` counts the rows. Auto Scout maps its GitHub title and creation time;
Watchdog keeps `[watchdog] <category>: <line>`; Design System and Dead Code keep their finding
title with its category.

### Filing rows and label gates

One row is published for every tracker issue carrying the family's label, and the row stays for
the issue's whole life. A family's read asks the forge for issues carrying its own label and
publishes a row for every answer; the label gate is membership, never set equality. An issue that
also carries `processing` — the label an Issues run writes through `forge::PROCESSING_LABEL` —
or any other unrelated label stays listed. Closure moves the row from `pending` to
`implemented`; nothing else withdraws it. The row's category is the body's own value (`##
Category` for the naming and responsibility families, `## Chapter` for API Standards), or the last
known category when the body no longer states one. No read proves a body.

| Family | Row source | Label gate |
|---|---|---|
| Auto Scout | `apply_read_rows` in `crates/devboard/src/workers/scout.rs` publishes one `ScoutIssueRow` per forge issue | the `scout` label, filtered by the forge and checked again for membership |
| Watchdog | the fingerprint ledger's `filed:<url>` dispositions, resolved by the dashboard's forge projection | no label: an issue is a row once the ledger records it, titled `[watchdog] <category>: <line>` |
| Design System | `apply_read` in `crates/devboard/src/workers/design.rs` publishes one `DesignIssueRow` per forge issue | the `design` label |
| Dead Code | `apply_read` in `crates/devboard/src/workers/dead_code.rs` publishes one `IssueRow` per forge issue | the `dead-code` label |
| MCP optimizer | `snapshot` issue rows in `crates/devboard/src/workers/mcp_optimizer.rs`, resolved through `projection.json` | no label: a title starting `[mcp-optimizer]` or a body line carrying `family:` |
| API Standards | `read_forge` in `crates/devboard/src/workers/api_standards.rs` publishes one `IssueRow` per forge issue | the `api-standards` label |
| Single Responsibility | `apply_read` in `crates/devboard/src/workers/single_responsibility.rs` publishes one `IssueRow` per forge issue | the `single-responsibility` label |
| Consistent Naming | `apply_read` in `crates/devboard/src/workers/consistent_naming.rs` publishes one `IssueRow` per forge issue | the `consistent-naming` label |

A filed body's provenance is proved once, at write time, inside the Devboard MCP `issue_create`
tool, against the tree as it stands at creation time. The proof reuses the family's own
`verify_filing`, skill reader, and glossary reader. A body that fails it is refused before the
issue exists: `issue_create` answers an error naming the concrete problem and the forge receives
no creation. An accepted filing is never proved again, so a later code change — including the
rename the issue itself requests — never withdraws its row, and a backlog filed before a rule
existed is published as it stands on the first read.

### Detail panels

`agent-detail` is declared by the descriptor. Auto Scout renders `scout-activity` and Design
System renders `design-activity`, both streamed as `agentActivity`. Watchdog renders its retained
cycle history (`watchdog-cycles`, `watchdog-cycle`,
`watchdog-cycle-at/-window/-action/-findings/-reason`, `watchdog-cycles-empty`), capped at the
newest 100 run directories. Each `runs/<cycle>/` records a bounded `cycle.json` beside its report,
and the panel reads that summary: a report carries the whole cycle evidence, which can reach tens
of megabytes, while a cycle row needs six fields.

### API Standards

API Standards is the `api-standards` descriptor. Its sidebar entry
`open-devboard-api-standards` opens the shared `agent-page` with
`data-agent="api-standards"`: the same core id sequence every background-agent page renders,
exactly one of `agent-start`/`agent-stop`, `agent-cadence`, `agent-last-run`,
`agent-next-run`, `agent-limit-hour`, `agent-limit-pending`, `agent-issues`,
`agent-issues-count`, `agent-sync-at`, and the pinned `agent-activity-bar`. It renders no
`agent-detail` and no `agent-documentation` panel, and `agent-count-api-standards` equals the
rendered row count. Its prompt section shows `.devboard/prompts/api-standards.md`, the file the
`/background-agent-api-standards` command reads, as read-only bytes exactly like the Auto Scout
prompt.

The normative source is the project OMP skill
`<REPO_DIR>/.omp/skills/devboard-restful-api-implementation/` — `SKILL.md` and its
`references/zalando-rest-rules.md`, whose rows read `| <rule id> | <MUST|SHOULD|MAY> |
<directive> |` grouped under the guideline's 15 REST chapter headings. Every cycle reads both
files; the skill is the sole normative text, the cycle makes no network request to the guideline
site, and it never invents a rule id, level, chapter, or directive. A finding cites the numeric
rule id, its level, its chapter, the skill's directive verbatim, and both skill paths. The
chapter heading is the finding's category in the filed-issues table.

A cycle audits the HTTP surface the dashboard server exposes: every route the server answers,
the 82 `METHOD /path` operations in `contract/command-map.json`, `POST /reports` and
`GET /reports/{id}`, `/ready` for
`GET` and `HEAD` with a `405` and `Allow: GET, HEAD` for every other method,
`POST /goal-proposals`, `GET /agent-runs/{id}/output`, and the static-file fallback, together with
any route added later. The audit input carries every Rust module under
`<REPO_DIR>/.devboard/crates/devboard/src` that names axum's request types or dispatches on the
request path — `http.rs` and `app.rs` today — with tests, fixtures, `target`, and `node_modules`
excluded. The route inventory is read from the dispatcher's `match uri.path()` arms and its
`uri.path().strip_prefix(...)` routes, and an arm that forwards to a handler takes its methods
from that handler, so a route added to the dispatcher appears in the next cycle with no engine
change. The per-run output socket frames, the MCP tool contract, and the static
asset contents are not audited.

A finding is filed only when the HTTP surface violates a MUST- or SHOULD-level rule. MAY-level
rules, stylistic preferences, and deviations outside the HTTP surface are recorded in activity
and never filed. Each filed issue is created in the origin with the exact `api-standards` label,
no title prefix, a non-empty title of at most 200 characters, and a body carrying the chapter,
the rule id, the level, the skill directive quoted verbatim, both skill paths, every evidence
path with a line range and a source quote copied verbatim, every affected endpoint with method
and path, the proposed change, and binary acceptance criteria. The worker proves each decision
before recording it: a citation that does not match the skill, evidence that is not in the named
file and span, a missing endpoint, or a claim of a filing the tool never recorded is dropped and
recorded, never reported as filed.

A finding is a duplicate when its normalized title — lowercased, whitespace runs collapsed,
trimmed — equals that of any existing `api-standards` issue in any state or any open issue in the
repository. A duplicate is skipped silently and counted in activity; the prompt forbids
restating, paraphrasing, or splitting a known finding to reach a count.

The page has the shared `agent-limit-hour` and `agent-limit-pending` fields, each empty
(unlimited) or an integer 1 through 100, defaulting to 10 per rolling hour and 5 open. The hourly
cap counts every `api-standards` issue created in the last rolling 60 minutes in any state; the
pending cap counts every open `api-standards` issue; one cycle files at most the smaller room and
100. A zero room files nothing and records each skipped finding in activity, and clearing a cap
resumes filing on the next cycle. A failed forge read files nothing and keeps the last known
rows. Caps never block the audit. `agent-cadence` defaults to 60 minutes, accepts 1 through 1440,
persists across reload and restart, applies without a worker restart, and starts no cycle sooner
than that interval after the previous cycle start; `agent-last-run` and `agent-next-run` show
both.

The turn is read-only: it never edits the checkout, creates a branch, commits, stashes, pushes,
builds, tests, installs, or starts another agent, and it writes nothing outside its cycle
directory and its worker state directory. Its only forge write is `issue_create`; it never
comments on, closes, relabels, or edits an issue. The worker writes only under
`<REPO_DIR>/.devboard/.tmp/api-standards/` and `<STATE_DIR>/api-standards/`, both inside the
repository root, and deletes nothing there.

Start preflight refuses before spawning a worker or writing state, naming the missing fact, when
the canonical source checkout carries no Rust source tree (an installed binary is refused), the
REST skill's `SKILL.md` or reference is unreadable, the reference carries no rule table, the
origin is not a supported forge, or its account cannot write. When the repository lacks the exact
`api-standards` label, preflight creates it with its documented color and description before
Start proceeds; a failed creation refuses Start naming the forge error. A failed audit, ACP turn,
forge read, or issue write records the failing step and its reason in activity and in
`agent-error`, files no issue for that finding, and never claims a filing that did not happen; a
failed forge read keeps the last known rows and follows the shared retry and `agent-sync-error`
policy. At most one audit cycle runs at a time: Start while a cycle runs, a cadence change, a page
open, a tab restore, or a reload never starts a second cycle. The API Standards worker tests prove
the entry, the shared page, the MUST/SHOULD filings with provenance, the MAY-only and duplicate
skips, the caps, the added route, the unchanged checkout and git state, the named preflight
refusals, and activity freshness.

### Design System

Design System is the `design` descriptor. Its sidebar entry `open-devboard-design` opens the shared
`agent-page` with `data-agent="design"` and `design-activity`. Its prompt section shows
`.devboard/prompts/design-system.md`, the file the `/background-agent-design-system` command
reads, as read-only bytes exactly like the Auto Scout prompt. While
started, it audits the interface source `<REPO_DIR>/.devboard/client` (`.svelte`, `.css`, `.ts`,
and the harness `index.html` entry) against the repository-relative documents `DESIGN.md` and
`design/tokens.json` (overridable with `DESIGN_SOURCE_DIR`, `DESIGN_DOCUMENT`, and
`DESIGN_TOKEN_DOCUMENT`). The documents are normative: a client value, state treatment, wording,
spacing, or placement they do not cover is a divergence.

Each cycle writes its input and request under `<REPO_DIR>/.devboard/.tmp/design/cycles/<id>/` and
runs one ACP turn. The prompt describes the complete audit and the agent files each admissible
divergence itself through the Devboard MCP `issue_create` tool with the exact `design` label. A
finding is admissible only in one of `color`, `typography`, `spacing`, `wording`, `state`, or
`placement`, with a documented principle or token and its quoted passage, exact evidence paths
with line ranges and quotes, every affected file, a proposed change, and binary acceptance
criteria. The worker reads the tool's records and re-reads the forge; it never reads, parses, or
corrects an `audit.json` answer, and a tool error is recorded in activity. Filed issues carry the
exact `design` label and no title prefix, and the prompt forbids repeating the normalized title of
an existing open issue or any existing `design` issue in any state.

The prompt receives the shared `agent-limit-hour` and `agent-limit-pending` values as `issueRoom`:
the hourly cap counts every `design` issue created in the last rolling 60 minutes in any state, the
pending cap counts every open `design` issue, and one cycle files no more than the smaller room or
100. The agent enforces the room by reading the issue list through the MCP read tools and files
nothing when it is zero, recording the skip in activity; clearing a cap resumes filing on the next
cycle. A transient forge read failure keeps the last known rows and retries on the shared schedule;
a permanent failure or a rate limit shows its reason at once. The periodic read asks the forge for
the `design` label instead of paging every issue, and the open-issue titles its duplicate guard
needs are read once at cycle start, so one sync stays inside its 30-second deadline against a large
history. Age alone never blocks filing: a read that succeeded before the cycle keeps filing even
when the audit outlasts the sync interval. Caps never block an audit, a documentation change, or
its release.

A documentation edit is admitted only when it establishes or corrects a standard evidenced by two
distinct interface surfaces or by an internal contradiction inside the documents. It may change
only `DESIGN.md` and `design/tokens.json`, must contain `## Design principles` and
`## UX principles` (adding either section when the current document lacks it), and must name
every added token in both the prose table and the token document. The agent never edits a
document to record a single literal and never legalizes a drift it reported. A draft that breaks
this contract is refused and recorded in activity without pushing and without an operator-facing
error; only a failed integration or push is reported as a cycle failure.

An admitted edit is pushed autonomously after the agent records the decision through the
Devboard MCP `design_release_request` tool with the summary and rationale: the worker creates one
worktree under `<REPO_DIR>/.worktree/`, commits only the two documents, fetches and integrates
`main` with every conflict resolved and every check rerun, pushes to `main` without force,
fast-forwards the integration checkout without discarding uncommitted work, removes the worktree
and branch, and reports the pushed commit. It never waits for a release workflow, a release, or a
deployment, and never runs the publish entry point. On a host project the pushed commit is the
completion; only in the harness source checkout does the Release Train release it on its own
schedule. A cycle with no
request makes no commit, push, or checkout update. A failed integration or push leaves the
pushed commit intact, never force-pushes, never reverts, and reports the failing step in
`agent-error` and activity.

The `/background-agent-design-system` prompt states this contract in its `Documentation push`
section: the
agent edits only its cycle draft, the worker pushes an admitted edit from one isolated worktree
under `<REPO_DIR>/.worktree/`, commits only the two documents, integrates `origin/main`, pushes
without force, and reports; the agent never edits the main checkout, never runs git, and never
releases.

Every successful documentation push appends one entry to the bounded `documentation` list in the
design state file, newest first and at most 20: the cycle's one-sentence summary, the push time,
its state, a version, the commit URL, the changed document paths, and the unified diff of the
removed and added lines. On a host project the state is `pushed`, the version is the
seven-character pushed SHA, and the activity says `pushed documentation <short>`; in the harness
source checkout the state is `released` and the version is the derived release version. A rejected document edit, a cycle with no admissible
decision, and a failed push add no entry. A state file written before the list existed loads with
an empty list rather than being quarantined. On the Design System page the `Documentation changes`
panel (`data-testid="agent-documentation"`) renders immediately above the Filed issues panel
(`agent-issues`); `agent-documentation-empty` states that no change has been pushed yet. Each
entry (`agent-documentation-entry`) shows `agent-documentation-summary`,
`agent-documentation-files`, `agent-documentation-at`, its `pushed` or `released` state, and the
version link `agent-documentation-version`; opening its `agent-documentation-summary` reveals the exact
`agent-documentation-diff` and closing it hides the diff again. The Filed issues table and its empty
state remain below the panel on every page.

Start preflight refuses before spawning a worker or writing state, naming the missing fact, when
the canonical source checkout lacks `.devboard/client`, either document is absent, the origin is
not a supported forge, the account cannot write, or `git`, `gh`, or the release credential
is missing. When the repository lacks the exact `design` label, preflight creates it with its
documented color and description before Start proceeds; a failed creation refuses Start naming the
forge error. Start publishes `starting` before the spawn and `running` once the state is readable.
At most one audit and release cycle runs at a time; Start, a cadence change, a page open, a tab
restore, or a reload never starts a second cycle.
State lives at `<STATE_DIR>/design/<repoKey(REPO_DIR)>/`; the lock, cycles, and worktrees stay
inside the checkout, and the worker's audit input never leaves the repository root.

### Entry points for background-agent crawls

Auto Scout, Design System, Dead Code, and Single Responsibility each begin a cycle from one
seeded entry point instead of a fixed survey. The Devboard MCP tool `entry_point` accepts a
`surface` of `scout`, `design`, `dead-code`, or `single-responsibility` and an optional `seed`,
and returns the chosen repository-relative `path`, a 1-based `line` inside that file, the
`surface`, and the `seed` used. It is read-only, absent from the mutating-tool set, creates no
file, and refuses an unknown surface, an empty eligible set, or a path that resolves outside the
repository.

The `scout` pool is every regular text file the repository actually keeps: in a git work tree
the tracked, untracked, and non-ignored files git reports, and in a root git does not own the
walk through that root's own `.gitignore` files. A path the repository's ignore rules exclude —
a secrets file such as `.env`, a generated tree, a scratch directory — never enters a pool, so
a seeded crawl cannot quote it into a filed issue. Either way the fixed trees `.git`,
`node_modules`, `dist`, `.worktree`, `.tmp`, and `.devboard/.tmp` are skipped. The `design` pool
is the configured Design System source set that `DESIGN_SOURCE_DIR` names, read through the same
audit input the Design System cycle uses. The `dead-code` pool is the repository's source-code
files: the picker discovers the extensions the host actually uses from files whose content is
shaped like code or a style rule, so a Ruby or Go host is not limited to this project's
TypeScript layout. The `single-responsibility` pool is that same source set narrowed to
components: a `*.test.*` or `*.spec.*` file is excluded, and so is any file under a
`fixtures/`, `tests/`, or `stubs/` directory, because a test, a fixture, and a stub describe
another unit's contract. No pool follows a symbolic link, and every entry is proven inside the
real repository root. A directory the walk cannot read is refused, never skipped: the picker
throws one `EntryPointError` naming every such directory by its repository-relative path and the
reason, so a pool that omits a subtree is never reported as a repository that lacks those files.
The scout pool's exclusions are also what its scan request publishes as `excludedRoots`, so the
prompt and the pool cannot disagree.

One surface and one seed over an unchanged eligible set always return the same path and line. An
omitted seed produces a fresh pseudo-random seed and returns it; replaying that seed with
`entry_point` reproduces the same pick, which is how a finished cycle's request can be re-read
and its crawl reproduced. Ten consecutive fresh seeds over a corpus of at least two eligible
files reach at least two distinct entry points.

Each scan and cycle calls the tool exactly once with its own surface and a fresh seed, writes the
returned `surface`, `seed`, and `entryPoint` into `<cycle>/request.json`, and names the path,
line, and seed in its activity. The prompt requires the crawl to start at that line and follow
imports, exports, references, callers, and callees outward until no new reachable file appears,
to record the reachable region in activity, and to admit only findings whose evidence lies inside
that region. Auto Scout keeps its 4-or-5 significance gate, Design System keeps its documented
standard, and Dead Code keeps the five dead-code categories below.

### Dead Code

Dead Code is the `dead-code` descriptor. Its sidebar entry `open-devboard-dead-code` opens the
shared `agent-page` with `data-agent="dead-code"` and `dead-code-activity`. Its prompt section
shows `.devboard/prompts/dead-code-removal.md`, the file the `/background-agent-dead-code`
command reads, as read-only bytes exactly like the Auto Scout and Design System prompts. It
defaults to a
60-minute cadence and 10 issues per rolling hour with 5 open, its limits are editable and
persisted, and a running worker applies a save without a restart.

Each cycle writes one request under `<REPO_DIR>/.devboard/.tmp/dead-code/cycles/<id>/`, runs one
ACP turn with that directory as its working directory, and never writes the checkout: no git
command, commit, push, or install runs in a cycle. The prompt names the seeded entry point and
the crawl rules above, then restricts every finding to exactly one detection category:

- `unreferenced-file` — a file never imported or referenced by any other file;
- `unreferenced-symbol` — an exported symbol or declaration with no reference;
- `unreachable-branch` — a branch or guard proved unreachable;
- `unused-dependency` — a declared dependency no source imports;
- `unmatched-selector` — a CSS selector that matches no element.

A filed issue carries the category, at least one repository-relative `path:lines` evidence entry
with a verbatim quote, the exact reference search that proves the absence, every affected file,
the concrete removal, and binary acceptance criteria. A finding without that proof is never
filed. The agent files each accepted finding itself through the Devboard MCP `issue_create` tool
with the exact `dead-code` label, no title prefix, one title line of at most 200 characters, and
the complete Markdown body; the worker reads the tool's records and re-reads the forge rather
than parsing an answer document.

A finding is a duplicate when its normalized title equals the normalized title of any `dead-code`
issue in any state, any open issue, or any draft-goal heading; `issue_create` enforces that guard
for the `dead-code` label and files nothing for a duplicate. One cycle files no more than the
smaller of the hourly and pending room, or 100 when both caps are empty; a cycle with no room
files nothing and records the skip in activity. A tool error is recorded in activity and ends
filing for that cycle without a retry or a second turn.

Start preflight refuses before spawning a worker when the state directory is outside the
checkout, the origin is not a supported forge, the account cannot write, `omp` or `gh` is
missing, the `/background-agent-dead-code` command is not installed, or the `dead-code` label
cannot be created. Start publishes `starting` before the spawn and `running` once the state is readable; at
most one cycle runs at a time for a checkout. Stop ends the worker and leaves the settings and
filed rows. State lives at `<STATE_DIR>/dead-code/<repoKey(REPO_DIR)>/`, the lock and cycles
stay inside the checkout, and a dashboard restart, page open, or tab restore starts nothing.

The periodic read records every resolution attempt, not just its empty version: a closed issue
whose commit no release contains yet keeps the attempt time and the reason on its row, and the
Shipped cell's tooltip shows that reason. The row is resolved again only when the published
release list changes, which retries every unresolved row at once, or after six hours, so an
unchanged read costs no forge call for a row it already failed to resolve. A release the row was
waiting for fills the version and clears the reason. The periodic read asks the forge for the
`dead-code` label instead of paging every issue and reading each match back, and the open-issue
titles its duplicate guard needs are read once at cycle start, so one sync stays well inside its
30-second deadline against a large history. A read that outlives that deadline is latency, not a
fault: the page stays `stale` with no `agent-sync-error`, the last read's rows stay, and the next
read runs on the normal 60-second cadence instead of spending the shared 1, 2, 4, and 8 second
failure schedule, so a slow forge never raises an error notification that files a board issue
back into the same forge.

### Single Responsibility

Single Responsibility is the `single-responsibility` descriptor. Its sidebar entry
`open-devboard-single-responsibility` opens the shared `agent-page` with
`data-agent="single-responsibility"`: the same core id sequence every background-agent page
renders, exactly one of `agent-start`/`agent-stop`, `agent-cadence`, `agent-last-run`,
`agent-next-run`, `agent-limit-hour`, `agent-limit-pending`, `agent-issues`,
`agent-issues-count`, `agent-sync-at`, and the pinned `agent-activity-bar`. It renders no
`agent-detail` and no `agent-documentation` panel, and `agent-count-single-responsibility`
equals the rendered row count. Its prompt section shows
`.devboard/prompts/single-responsibility.md`, the file the
`/background-agent-single-responsibility` command
reads, as read-only bytes exactly like the Auto Scout prompt.

The normative source is the project OMP skill
`<REPO_DIR>/.omp/skills/devboard-single-responsibility-principle/SKILL.md`. It is the only
normative text of a cycle: the agent reads it once and quotes it verbatim. Its
`## Architectural Violations` section publishes exactly five categories:

- `mixed-responsibilities` — unrelated concerns share one component;
- `divergent-change` — one component changes for multiple independent reasons;
- `accidental-aggregation` — unrelated functionality is grouped for convenience;
- `responsibility-leakage` — a component implements another component's responsibility;
- `artificial-fragmentation` — a cohesive responsibility is split into trivial components.

A candidate outside those five is recorded in activity and never filed. Every issue carries
exactly one component and exactly one category: two violations proved in one component are two
issues, and one violation proved in two components is two issues. Never two of either in one
issue.

Each cycle writes `<REPO_DIR>/.devboard/.tmp/single-responsibility/cycles/<id>/request.json`
naming the `surface`, `seed`, `entryPoint`, the five `categories`, the `skillPath`, the
normalized `knownTitles`, `issueRoom`, `maxPerHour`, `maxPending`, and `createdAt`, runs one ACP
turn with that directory as its working directory, and writes nothing in the checkout. The crawl
starts at the seeded entry point, follows imports, exports, references, callers, and callees
outward, records the reachable region in activity, and admits only evidence inside that region.
A filed issue carries the category, the affected component, the skill path, the category's
directive bullet quoted verbatim, the reason its responsibilities are mixed, at least one
repository-relative `path:lines` evidence entry with a quote copied from exactly those lines, the
concrete refactor, and binary acceptance criteria. The title is one plain line of at most 200
characters with no prefix, and the issue carries the `single-responsibility` label; the label gate
is membership, so an unrelated label it gathers later never withdraws its row.

A candidate is a duplicate when its normalized title — lowercased, whitespace runs collapsed,
trimmed — equals that of any `single-responsibility` issue in any state, any open issue, or any
draft-goal heading. The prompt reads the tracker and skips duplicates, and `issue_create`
enforces the same guard for the `single-responsibility` label and files nothing for a duplicate.
The page's limits are each empty (unlimited) or an integer 1 through 100, defaulting to 10 per
rolling hour and 5 open. The hourly cap counts every `single-responsibility` issue created in the
last rolling 60 minutes in any state; the pending cap counts every open one; one cycle files at
most the smaller room and 100. A zero room files nothing and records every skip in activity, and
a failed forge read files nothing while keeping the last known rows. `agent-cadence` defaults to
60 minutes, accepts 1 through 1440, persists across reload and restart, applies to a running
worker without a restart, and starts no cycle sooner than that interval after the previous cycle
start.

The worker files nothing itself. It reads the MCP tool log's `issue_create` records and re-reads
the forge's `single-responsibility` labelled set. Provenance is proved once, at write time, inside
the `issue_create` MCP tool, against the tree as it stands at creation time — the category, skill
path, directive, component, evidence quote, refactor, and acceptance criteria — so a body that
fails the proof is refused before the issue exists and recorded as a failed tool call. An
accepted issue is never re-proved, and every labelled issue it reads back is published as a row
for the issue's whole life: a later refactor that moves the cited evidence, or any unrelated label
added later, never withdraws it. A tool error files nothing and is recorded, never claimed as a
filing. A tool error that names a forge request bound
that expired — the forge was slow, not broken — is recorded in activity and leaves no reason on
the card, so the next cycle files again instead of the dashboard raising an error notification
that returns as a new board issue for the same forge; any other tool error still sets the cycle's
reason. The issue lands in the origin: on GitHub
through the forge-auth wrapper and `gh`, on Gitea through the HTTP API with the identity
`forge-auth check` selects. The periodic forge sync marks a known row `pending` while its issue
is open and `implemented` once it is closed, and records a failed sync in `agent-sync-error`
without dropping rows. That sync reads only the `single-responsibility` labelled set, which the
forge filters server-side; the open-issue titles its duplicate guard needs are read once at cycle
start, where a slow forge keeps the last known titles instead of failing the cycle, so one sync
stays inside its 30-second deadline against a large issue history.

Start preflight refuses before spawning a worker or writing state, naming the missing fact, when
the skill is missing, unreadable, or resolves outside the repository, the state directory is
outside the checkout, the origin is not a supported forge, the account cannot write, `omp` or
`gh` is missing, the `/background-agent-single-responsibility` command is not installed, or the
`single-responsibility` label cannot be created with its documented color and description. At
most one cycle runs at a time per checkout: Start during a cycle, a cadence change, a page open,
a tab restore, or a reload starts no second cycle, and a replacement dashboard drains an older
live worker of the family. Stop ends the worker and leaves the settings and filed rows. State
lives at `<STATE_DIR>/single-responsibility/<repoKey(REPO_DIR)>/`, the lock and cycles stay
inside `<REPO_DIR>/.devboard/.tmp/single-responsibility/`, and a cycle leaves
`git status --porcelain` and `git rev-parse HEAD` unchanged. The worker tests
proves the entry, the shared page, the seeded entry point, the excluded test and fixture files,
one issue per component and violation with provenance, the five-category restriction, dedupe, the
caps, the label, the preflight refusals, the read-only checkout, single flight, and activity
freshness against a stub ACP peer and a stub `gh`.

## Harness watchdog

Watchdog is a detached worker started and stopped from the dashboard, not a systemd timer. It is
one machine-level instance per host root; every dashboard on that root reads the same worker state
and ledger regardless of its `STATE_DIR`:

- `<root>/.devboard/.tmp/watchdog/worker.json` — lifecycle, pid, last/next run, error, notice.
- `<root>/.devboard/.tmp/watchdog/settings.json` — cadence and nullable caps.
- `<root>/.devboard/.tmp/watchdog/control/` — stop, cadence, and limits commands.
- `<root>/.devboard/.tmp/watchdog/state.json` — the unchanged version 2 ledger.
- `<root>/.devboard/.tmp/watchdog/lock` — the unchanged machine lock.
- `<root>/.devboard/.tmp/watchdog/runs/` — unchanged run directories.
- `<root>/.devboard/.tmp/watchdog/projection.json` — the last successful forge projection.

The worker survives a dashboard restart; a replacement dashboard reattaches and can control it
when it owns the recorded `STATE_DIR`. The machine lock still serializes cycles. Stop persists
`enabled: false`, releases the lock, and leaves no live child; during a cycle it stays `stopping`
until that cycle finishes and starts no further cycle.

Stop waits a ten-minute cycle grace: a signal or a control command sets the same stopping flag,
the worker finishes the running cycle, and then publishes `stopped`. The dashboard re-reads
`worker.json` and signals only when that state still is not `stopped` after the grace, sending
`SIGTERM` first and `SIGKILL` two seconds later. The ledger is persisted after every successful
issue creation or comment, so a hard kill cannot leave an accepted filing unrecorded.

The legacy `devboard-watchdog.timer` is no longer the scheduler. While it is active or enabled,
the Watchdog page shows `agent-blocked` naming it, disables `agent-start`, and offers
`agent-disable-timer`, which runs `systemctl --user disable --now devboard-watchdog.timer` only
after the click and then re-reads the gate. No other `systemctl` mutation runs from the dashboard.
`watchdog/install.ts`, `watchdog/units/`, and the `watchdog:install` script are removed;
`watchdog:uninstall` and `watchdog/systemd.ts` remain for removing an old unit.

Watchdog's Start preflight requires the canonical root with `.devboard`, the forge write access
its delivery needs, and no active or enabled legacy timer; a refusal names the missing fact,
spawns nothing, writes no state, and renders `agent-error`.

The cycle itself is unchanged: it detects and reports, never fixes, reading the previous interval
of journal and omp evidence, filing one issue per fingerprint, and commenting on recurrences after
24 hours. A failing `gh` call leaves the fingerprint pending for the next cycle; a fingerprint
already `filed:<url>` is never filed again. No cycle closes an issue. A fingerprint covers the
category and the normalized evidence line only: the per-occurrence `raw-http-request` capture path
omp appends to an error it logs is removed, so repeated occurrences of one failure file one issue.
omp's own thinking-loop notice — `Thinking loop detected; aborting stream for retry.` — is a
recovery it performs itself, so it is never a finding; a turn that cannot recover still files its
provider-error record. A `Python runner stderr` warning whose traceback ends in `KeyboardInterrupt`
is the runner stopping the cell it ran, which is how it exits, so it is never a finding either; a
runner traceback that ends in any other exception still files its `omp-warn` record. An omp
`Session persistence error.` whose cause is `ENOSPC` is the host filesystem being full: the peer
keeps its session in memory, no repository change can free the disk, and filing would spend the
cycle's budget and write more bytes to the same full disk, so it is never a finding; a session
persistence failure with any other cause still files its `omp-error` record. An
`AgentStorage failed to record model perf: SQLiteError: database is locked` warning is the peer's
own best-effort performance bookkeeping losing a write lock to another concurrent peer on the same
host, and the turn continues, so it is never a finding; the same record failing for any other
reason still files its `omp-warn` record. A `Skill description cache unavailable` warning whose
cause is `database is locked` is the same contention on the peer's lazy local skill-description
cache: the description is truncated locally instead of cached, and the turn continues, so it is
never a finding; the same cache failing for any other reason, and a `Skill description cache read
failed` warning, still file their `omp-warn` record. A `Skill description compression failed`
warning whose cause is `database is locked` is that same contention on the cache's background
description compression: the peer keeps the description it already truncated locally and the turn
continues, so it is never a finding; the same compression failing for any other reason still files
its `omp-warn` record. An omp
`judgment candidate failed` warning that names the interval omp skips that candidate for is its
judge stepping past a model provider that rejects the account's credential — operator state no
repository change can configure — and the judge continues with another candidate, so it is never a
finding; a candidate failure that names no skip is not a recovery and still files its `omp-warn`
record. A Codex account the backend denies is the operator's provider configuration, not a
repository defect: discovery continues for every other account, no repository change grants that
account access, and the `Codex model discovery skipped an account denied by the backend` warning is
therefore never a finding.
A `model discovery failed for provider` warning is omp probing a configured provider for its model
list when a peer starts and leaving that provider out of the peer's model set while the turn
proceeds with the providers it reached. The probe reports the provider's own state: an optional
local server that is not running answers `ECONNREFUSED`, a probe times out, and a URL that serves
something else answers an HTTP status — llama.cpp's default `http://127.0.0.1:8080/` is the
dashboard's own port, whose `/models` answers `404`. Provider, network, and operator configuration
on the host produce every cause, no repository change starts a provider or corrects its URL, and
the warning is never a finding whatever cause it names.
An omp `Session exit recorded` warning is that peer writing down the exit of a session it hosted —
the signal it received, its session file, and the tool calls still in flight — whenever a
supervisor stops it, so it is omp's own shutdown bookkeeping rather than a failure and is never a
finding; the same record carrying an attached error still files its `omp-warn` record.
A `Daemon broker list failed; continuing without service state:` warning is omp's local daemon
broker not answering the service-state list a turn attaches — a timed-out request, an unavailable
socket, a closed connection, or an unset token or environment — and omp continues the turn without
that state. Every cause is broker or operator environment state on the host, the warning records
the recovery omp performs, and no repository change fixes it, so it is never a finding.
An `update-error` record reading `release check failed: ...` is the retired Bun harness's `npm`
release check, with its forge feed as fallback, failing on a host that still runs that harness:
this line reads the published release manifest and journals `update check failed: ...`,
`update install failed: ...`, or `host sync failed: ...`, so no process of this line writes that
prefix. The failing process belongs to a host the operator reinstalls and no change here can fix
it, so the record is never a finding; an `update-error` record of any other shape still files.

The ledger outlives a forge change: an entry may name an issue filed through another forge, or
through the same project under a different instance. The delivery reports the URLs its configured
forge serves, and the cycle never comments on one it does not. Such an entry stays filed in the
ledger, is listed under `unowned` in `report.json` and under `Issues on another forge` in
`report.md`, and makes the cycle `skipped` instead of `failed`; a failed write never masks a
ledger entry that this forge cannot address.

A cycle reads only real dashboards. A verification fixture is invisible: a dashboard whose
repository root sits in `.devboard/.tmp` or `.devboard/.test-tmp`, or that reads a local release
directory (`DEVBOARD_RELEASE_DIR`), is skipped, because its deliberate release, install, and
server failures prove a script's, or a crate test's, assertion. The live watchdog verification
opts back in with `DEVBOARD_WATCHDOG_FIXTURE=1`.

### Deduplication gate

No new issue is filed until a deduplication agent has decided the whole candidate set. In every
cycle with at least one candidate — a finding with no issue in the ledger and no open issue
currently covering it — the watchdog makes one request to the configured agent before any forge
create call. The request carries the repository identity and, for every candidate, its category,
fingerprint, normalized line, first and last seen times, count, contributing instances, and the
cycle window. It never carries an open-issue list, snapshot, or summary.

The agent reads the repository's currently open issues itself through the Devboard MCP read tools
(`issues_list` and `issue_get`). It files each unique candidate itself through the MCP
`issue_create` tool and records each duplicate disposition, against an open issue URL or another
candidate's fingerprint, through the MCP `watchdog_duplicate_record` tool. A duplicate creates and
comments on nothing. The tools write `<run-dir>/dedup-records.jsonl`: `issue_create` writes the
`filed` record beside the issue it created and requires the candidate `fingerprint` while a
deduplication run is recording, so every filing is attributable to its candidate. The cycle reads
those records and never asks for, parses, or validates an answer object. A candidate with no record
stays pending, so a failed tool call files nothing and the next cycle retries it. A duplicate of
an open issue is suppressed silently: no issue, no comment. Its ledger entry records
`duplicate:<url>` with no `filed:` disposition, so it is never treated as filed and never takes a
24-hour recurrence comment. `issues_list` reads every open issue page by page and reports
`truncated: true` when an explicit `limit` or a forge read ceiling kept the older rows back, so an
open issue below one `list` page is never invisible by silence. Each read answers within the peer's
30-second MCP request deadline; one that outlives it answers with its own latency instead, so a
slow forge is recorded and deferred rather than abandoned by the client with no cause the cycle can
report.

A deduplication tool call that fails records its failure in `<run-dir>/dedup-errors.jsonl` beside
the read and decision files, naming the tool and the forge's own refusal. The cycle never reads
that refusal as an empty open set: when a turn recorded no read and no decision, `report.json`
names the recorded failure — `the deduplication agent failed: <tool>: <refusal>` — and a turn that
read the open set but had no decision recorded for a candidate names the same failure in that
candidate's `reason`. A refused credential therefore reports its HTTP status and message instead
of reading as a repository with no open issue. The Gitea client resolves a refused token to the
repository's public view before the turn records any failure, so a token Gitea accepts for the
repository but refuses at the `/user` account probe still reads the open set; only a repository
that needs the credential answers 401 again, and only that refusal is recorded.

A completed turn whose only recorded failure names a timed-out read met a slow forge, and one that
names a `5xx` answer, a reset connection, or no answer at all met an unavailable one; neither is a
refused read. The cycle defers in both cases instead of failing: every candidate the turn never
decided stays pending with a `deferred` decision naming the read that failed, `report.json` carries
`action: deferred` with that reason (`the forge read is slow: <error>` or
`the forge is unavailable: <error>`), and the cycle files no issue and exits zero. A stalled or
unavailable forge is therefore never handed an error notification, a filed board issue, or an
immediate walk of the pages that failed. The next cadence sends the same candidates again, and a
refusal the forge actually answered — a `4xx` status — still fails the gate as above.

Suppression is open-only. While the matched issue is open, the candidate is not sent again. Once
that issue is closed, the next cycle that observes the same evidence sends the candidate to the
agent again, and it is filed when the agent judges it unique. Candidates the agent marks
duplicates of one another produce at most one issue for the group, named by its representative in
`report.json`. Filing caps are applied after deduplication, so only unique candidates consume
room; previously filed entries keep their dispositions and their recurrence comments.

The gate fails closed. If the agent cannot be started, exits nonzero, or stops before recording a
single decision, the cycle creates no issue and makes no comment, keeps every candidate pending,
records the reason in `report.json`, and exits nonzero. A turn its bounds end keeps every decision
it recorded: a filed candidate keeps its issue and a recorded duplicate stays suppressed, while a
candidate with no record stays pending. The peer's deadline is silence, not the length of the turn
— four minutes without a single event — so a forge that answers slowly never kills a productive
turn, and one whole turn is capped at fifteen minutes so a peer that never finishes cannot hold the
cycle. A candidate whose tool call failed has no record and stays pending. The next cycle retries
the same candidates through the agent. There is no whole-answer coverage check and no re-ask for a
rewritten answer.

`report.json` carries a `deduplication` section with the number of candidates requested, the
number of open issues the agent read, every candidate's disposition (`unique`, `duplicate` with
`issue` and/or `representative`, `deferred` with `reason` for a slow or unavailable read, or
`failed` with `reason`), and the candidates suppressed because their matched issue is still open.
The existing `action`, `reason`, `findings`, `issues`, and `pending` fields keep their meaning, and
`/api/watchdog`, the Watchdog page, and the footer indicator are unchanged.

### State-directory cleanup

Every cycle sweeps each covered state directory. Covered directories are the canonical checkout's
`.devboard/.tmp`, every `*/.devboard/.tmp` directly under the canonical root's parent, every
`<root>/.worktree/*/.devboard/.tmp` for the root the sweep runs against, and the `STATE_DIR` of
every live dashboard the cycle discovers, de-duplicated by real path. Entries older than seven
days are deleted; these are never deleted at any age:

- `.tmp/state/`, `.tmp/journal/`, and `.tmp/worktree-cleanup/`.
- `.tmp/providers/credentials.json`, `.tmp/providers/credentials.backup.json`,
  `.tmp/providers/selection.json`, `.tmp/state/provider-credentials.json` (the credential-loss
  presence marker), and, in every selection directory that is not removed, `agent.db*`,
  `models.db*`, `skill-descriptions.db*`, `config.yml`, `mcp.json`, and `devboard-mcp.ts`. The
  transcript tree has its own rule below.
- `.tmp/watchdog/state.json`, `latest.json`, `lock`, `worker.json`, `settings.json`,
  `projection.json`, and `control/`.
- `.tmp/orchestrator/state.json`, `ledger.json`, and `lock`.
- `.tmp/issues/` and `.tmp/flow/` in full.
- `.tmp/coach/` in full: worker, settings, control, ledger, lock, runs, latest report, and the
  forge projection its caps count.
- `.tmp/goal-drafts/` in full: every draft's owner run record, activity, pending question,
  control directory, lease, and reload handoff. An elaboration waiting on an operator answer is
  still running however long it waits, and a finished draft's status is its only record.
- `.tmp/scout/<24-hex>/`, every repository's Auto Scout settings, worker state, and control
  commands, so a stopped worker keeps its caps and cadence.
- the run directory of the cycle performing the sweep, and a live `devboard-<pid>.lock`.

- any `lock` file whose content records a live `LockOwner`, such as the checkout-anchored
  `.tmp/scout/lock` a running Auto Scout holds. A lock whose owner is gone is swept, and the
  rest of `.tmp/scout/` — stale scans and issue bodies — follows the ordinary age rule.

#### Provider transcripts

Inside every covered state directory, `providers/agents/` obeys one rule. A transcript
`<selection>/sessions/<project>/<stem>.jsonl`, its sibling directory `<project>/<stem>/`, and a
file under `<selection>/blobs/` are removed once the unit's newest file is older than seven days
(`7 * 24 * 60 * 60 * 1000` ms). Two floors always win: no file younger than 24 hours is ever a
candidate, and once a tree holds more than 1,000 transcripts the newest 1,000 by mtime are never
candidates at any size. After the age pass, `providers/agents/` is capped at `1_073_741_824`
bytes: the oldest remaining units are evicted until the tree fits or only floored units remain. A
selection directory `providers/agents/<dir>` is removed in full when `<dir>` with one trailing
`-watchdog-dedup` stripped matches no `subscriptions[].id` in `providers/credentials.json` and no
file inside it is younger than 24 hours; a directory whose identifier matches a subscription is
never removed, and a missing or unparseable credentials file removes none.

#### Worktrees and branches

The same pass removes an abandoned worktree under `<root>/.worktree/` or `<root>/.worktrees/`,
and every registered worktree inside the checkout. A worktree leaves only when its HEAD branch is
an ancestor of `main`, `git -C <path> status --porcelain` is empty, no live process has its
working directory inside it, and it is neither the sweep's own directory nor the checkout a running
dashboard serves. There is no idle gate for a merged worktree. A dirty worktree, an unmerged
worktree, a detached HEAD, and a worktree a live process holds always stay in the default pass. A
registered worktree leaves through `git worktree remove` (never `--force`); an unregistered
directory with a `.git` file in the same clean, merged state leaves through directory removal after
`git worktree prune`, which runs on every real pass. `.worktree/.test-tmp` and any directory without
`.git` are never touched. When a worktree leaves, `git branch -d` deletes its merged branch. A
branch with unmerged commits and no worktree checkout is kept until it is idle 30 days; then `git
format-patch main..<branch>` is written under
`.devboard/.tmp/worktree-cleanup/branches/<branch>.patch` and the branch is deleted. A branch
checked out in any worktree is never deleted.

The aggressive profile (`devboard cleanup --aggressive`, and the Goal lifecycle's own pass) also
removes a clean unmerged worktree once both its branch commit and its directory have been idle for
24 hours. It writes the same patch first, then removes the worktree and `git branch -D` its
branch, so an abandoned attempt survives as a patch. No worktree directory, and no worktree build
directory, modified in the last hour is a candidate, so a checkout an agent is still populating
never leaves under a concurrent pass. The Goal lifecycle runs this pass when a run starts, after
every lane ends, and when the run ends; while another lane is live it uses the default retention
and only reclaims merged worktrees and build output.

#### Build output

Under `.devboard/target/debug/deps`, files named `<stem>-<16 hex>.<ext>` are grouped by
`<stem>.<ext>`; only the newest file by mtime in each group survives and the rest are removed. If
`target/debug` still exceeds `21_474_836_480` bytes afterwards, the whole directory is removed.
Neither step runs while a `cargo` or `rustc` process builds inside the canonical checkout; the
`cargo run` wrapper that started a manual sweep is not a concurrent build. The dedup step leaves
`target/debug/devboard` and every file outside `deps`; only the cap backstop removes them. A missing
or unreadable `target/debug/deps` is reported, not treated as empty.

The same pass removes every checked-out worktree's `<worktree>/target/debug` and
`<worktree>/.devboard/target/debug` in full, for every registered worktree and every entry of
`.worktree/` and `.worktrees/`. The worktree directory and its branch stay; only the reproducible
build output leaves. A worktree whose directory, or whose serving dashboard's checkout, holds a
live process's working directory keeps its build output. A live build elsewhere does not hold it
back: the canonical checkout waits only for a `cargo` or `rustc` process working inside that
checkout, and a worktree waits only for a process working inside itself. The build output is
removed before the worktree pass runs, so a worktree that pass removes has already been reported by
its build candidate. Without this rule an abandoned unmerged worktree, which the default worktree
pass never removes, grows its build tree without bound on the filesystem the CI runner builds on.

Run the sweep by hand from `.devboard`:

```bash
devboard cleanup --dry-run --root <root> --json                 # print candidates; change nothing
devboard cleanup --once --root <root> --json                    # remove exactly those candidates
devboard cleanup --once --aggressive --root <root> --json       # plus idle unmerged worktrees
```

The JSON carries `roots` (state directories), `worktrees`, and `builds`; a dry run's `candidates`
are the paths the following real pass reports in `removed`.

The manual watchdog CLI remains:

```bash
devboard worker watchdog --once --repo <root> --collect --dry-run   # print one cycle
devboard watchdog uninstall                                         # stop, disable, remove legacy unit
```

The Rust watchdog tests prove the dashboard-started lifecycle, shared page ids, retained history,
the removed GET endpoint, and the footer indicator. The worker tests start the seeded dashboard's
watchdog through its Start control (not systemd), wait for a real cycle to file the seeded marker,
assert the ledger entry, title, and body, and close the issue in cleanup. The client unit tests
cover all five agent pages and the Design System route through the same shared interface; no
browser driver is involved.

## MCP optimizer

MCP optimizer is the `mcp-optimizer` descriptor in the shared background-agent contract: label
`MCP optimizer`, scope `repository`, cadence default 60 minutes, at most 2 issues per cycle, and
10 filings per rolling hour. `maxPending` remains a visible setting but no proposal is queued: the
synthesis turn files directly or records a skip. Its page is the shared `agent-page` with
`data-agent="mcp-optimizer"` and every shared core id; `agent-detail` renders the shared cycle
history. Opening, selecting, restoring, or reloading the page starts nothing. Start and Stop
command one detached worker per repository state directory.

MCP optimizer's files live under `<STATE_DIR>/coach/`: `worker.json` (published lifecycle),
`settings.json`, `control/`, `state.json` (the ledger), `lock`,
`runs/<cycle>/report.json|report.md|cycle.json`, `latest.json`, and `projection.json` (the
dashboard's last forge projection, rendered by the page). The directory keeps its historical
`coach/` name: an upgrade can leave a worker of the previous harness version live on the same
lock, control channel, and ledger, so moving the state would strand that worker and start a
second one beside it. The synthesizer also needs the generated per-peer directory under
`<STATE_DIR>/providers/agents/`, written with the same shared helpers every peer uses. Start reaches
`starting` before the worker exists and `running` once its state is readable; Stop reaches
`stopping` and then `stopped` after the running cycle ends and before any further cycle starts. A
stopped worker is not restarted by a dashboard restart, a page open, or a tab restore; a live
worker owned by another dashboard's state directory reads `running` with `owned: false`, cannot be
stopped from this dashboard, and Start is a no-op with a notice. Start preflight requires a GitHub
or Gitea origin and a write-capable account; a refusal names the missing fact, writes no state,
spawns nothing, and renders `agent-error`.

### Evidence

One cycle's window is the 24 hours ending at cycle start. It reads:

- every `.jsonl` under `<STATE_DIR>/providers/agents/*/sessions/**` whose `session` record names a
  `cwd` equal to the resolved `REPO_DIR` or inside `<REPO_DIR>/.worktree/`; any other cwd is
  ignored. Selection reads file metadata and the `session` header only: a transcript last written
  before the window starts is skipped, and the newest 1,000 selected files by session start are
  the only ones parsed. The report carries `truncated: true` with the totals when files were left
  out.
- this repository's dashboard journal, live and rotated, keeping the in-window records of kinds
  `question`, `acp-stderr`, `activity`, `run-start`, and `run-stop`, de-duplicated across a
  rotation exactly as the existing journal reader does.

Malformed JSONL lines and sessions without a usable timestamp, `cwd`, or id are counted and
skipped; they never abort the cycle. The report carries the window, session count, journal record
count, malformed count, and skipped-session count. Nothing under `$HOME`, `/tmp`, another checkout,
or outside `REPO_DIR` and `STATE_DIR` is read.

### Families

A cycle turns the window into families. One bash command yields one normalized key: the command is
trimmed, a wrapping `( cd <path> && ... )` is unwrapped, a leading `cd <path> &&` segment is
dropped, and the first remaining segment whose command is not an inspection prefix is kept. Pipes
(`| tail -N`, `| head -N`, any `| <command>`) and redirections (`2>&1`, `> <path>`, `2> <path>`,
`< <path>`) are stripped. The existing replacements then apply: a leading environment assignment
becomes `<env>`, the repository root becomes `<repo>`, `.worktree/<name>`, UUIDs, ISO timestamps,
and seven-or-more hex runs are replaced, and a `git -C <dir>` prefix becomes `git`. The family key
is the remaining tokens up to the first `--flag`, so `devboard publish 2>&1 | tail -40`,
`devboard publish | tail -60`, and `( cd /checkout && devboard publish )` are all
`devboard publish`,
while `git push origin HEAD:main` and `git push origin other` stay separate. Two families never
merge when their tokens before the first flag differ.

A nonzero exit whose command matches an inspection prefix is normal and produces no evidence. Every
other bash call attaches to its family as an occurrence; an errored mutating tool call (`edit`,
`write`, `multiedit`, `apply_patch`, `patch`, `ast_edit`) attaches to a family named for the tool;
a read-only tool error is ignored. A retry loop (one call identity at least three times, at least
two after an error) adds weight to the repeated command's family and never forms its own family. A
journal `question` repeated in at least two scopes becomes `question: <normalized text>`; an
`acp-stderr` line repeated in at least two scopes becomes `run-failure: <normalized line>`.
Sessions and commands owned by MCP optimizer (`.devboard/mcp-optimizer`, an MCP optimizer run
cwd, and the MCP optimizer worker invocation), fixture-only commands (`true`, a no-op `echo`,
`i: noop`), and anything under `.worktree/` or `.devboard/.tmp/` are excluded from families and
excerpts.

Each family carries `key`, `kind` (`command`, `question`, `run-failure`), `calls`, `sessions`,
`days`, `firstAt`, `lastAt`, `fragments` with counts, and at most five excerpts. An excerpt holds
the command bounded to 300 characters, its exit status, at most 10 output lines and 2,000
characters, and the session title. The score is `sessions * days * calls` after normalization. The
selection sorts by score descending with ties by key ascending and takes at most 20; the report
carries the selected keys in order and the omitted count. Identical evidence and clock produce
identical families and prompt bytes.

### Synthesis and validation

Each selected family gets exactly one ACP synthesis call, at most four at a time, with a
240-second timeout. The peer is `AGENT_COMMAND` (default `omp acp`) built from every enabled
OpenCode Go subscription, led by the dashboard's published selection when it still names an enabled
key and otherwise by the operator's list order, pinned to
`opencode-go/deepseek-v4.1-flash`; permission and elicitation requests are cancelled. The MCP
optimizer does not probe the usage endpoint: a quota read cannot decide whether a cycle finishes,
so it follows `selection.json` instead. A credential rejection the peer reports in its ACP error
frame or stderr rotates to the next enabled Go subscription and, when none is left, fails closed;
a 401 or "unauthorized" quoted inside assistant text never rotates. The prompt starts with a
`## Manifesto`, carries the family summary, every fragment with its count, at most five excerpts,
the MCP catalog as each tool's mounted route, session-tool binding, and title, plus every `covers`
entry, every open MCP optimizer issue as
number/title/URL, the configured allowlist, `maxIssuesPerCycle`, the rolling-hour room, the family
tag, and the exact body sections; it stays under 24 KiB, and its first rule states that the turn
runs no repository read, search, list, or command. A peer that runs out of its own wall-clock
budget is slow model latency, not a refusal: its family is recorded as `deferred` with rule
`timeout`, stays unmarked in the ledger, and the next cadence reconsiders it. A cycle whose
synthesis calls all timed out records `action: deferred` with its reason and exits zero, so no
error notification is raised for a slow peer. Every other all-failed cycle records the failure and
files nothing. Within a cycle that also has successful calls, a timed-out call is recorded as
`deferred` for its family and any other failed call is recorded as failed; neither discards what
the other calls filed.

The agent reads the open MCP optimizer issues through the MCP read tools and files at most one
proposal itself through the MCP `issue_create` tool, or records why it filed nothing through
`mcp_optimizer_proposal_skip`. There is no synthesis answer object, no deterministic proposal
validator, and no `pendingFiling` queue. A proposal the agent does not file is recorded as
`skipped` with its reason; the next cycle reconsiders the family. The tool records are the only
filing evidence, and a tool error is recorded for that family.

The MCP optimizer page's Prompt disclosure shows that same prompt as one read-only template
(`agent-prompt-template`, with the text in `agent-prompt-template-text`), not as a prompt file and
not as an absence. The dashboard serves it from the worker's own
`workers::mcp_optimizer::prompt_template`, the renderer `synthesis_prompt` also uses: both build
their text from one fixed manifesto, one section heading list, one `Rules:` bullet list, and one
catalog/allowlist/limit/issue rendering, so the manifesto, the section headings, and the `Rules:`
bullets cannot drift apart. The dashboard's cached open-issue rows are parsed into the worker's
`OpenIssue` values and the settings come from the worker's `read_settings`, so the page and the
synthesis call read the same allowlist and limits. An integration test asserts the frame served
for `getAgentPrompt("mcp-optimizer")` equals `prompt_template` for the same settings and issues —
including the `- Everything this call needs is above.` bullet — and that the allowlist rule counts
characters rather than bytes, so a 200-character entry of more than 200 bytes survives both
the page and a settings save. The per-family sections show `<family>`, `<fragments>`, and
`<excerpts>`; the live sections name the current catalog, read the allowlist and limits from
`<STATE_DIR>/coach/settings.json` on each connect, and list the dashboard's current open issues
filtered by `[mcp-optimizer]` title or `family:` body, sorted by number, or state that the open
MCP optimizer issues could not be read before the first successful read. Opening, closing,
restoring, or reloading the disclosure writes nothing and starts nothing, and no editor, Save, or
chat exists for MCP optimizer.

### Filing, caps, and the ledger

A tool proposal files `[mcp-optimizer] <family key>`; a prompt proposal files
`[mcp-optimizer] prompt: <family key>`. The body carries exactly one `## Family`, `## Evidence`,
`## Proposed tool` or `## Proposed prompt`, `## Acceptance`, and `## Rationale` section in that
order. The tool section holds a fenced JSON block of the proposed tool, its covers list, and the
exact allowlist entry the implementer must add. The body carries
`family:<first 12 hex of SHA-256 over the key>`. Every title, body, and failure reason is redacted
before the bytes leave the process: against the worker environment, against every API key
registered in the Providers store, and against the GitHub, Gitea, GitLab, npm, OpenCode Go, and
OpenRouter token shapes.

Before filing, the agent reads the repository's open issues. A family is skipped when an open issue
has the exact computed title or its body contains `family:<tag>`; the skip is recorded as
`duplicate` with the existing URL and the URL and number of the issue the turn just filed, and
nothing closes or comments on that issue. There is no suppression, no cooldown, and no recurrence
comment.

`maxIssuesPerCycle` (1 to 20, default 2) caps filings per cycle, and `maxPerHour` caps filings per
rolling hour. Each family's prompt receives a `filingRoom` of 0 or 1 after the caps and the already
filed count, and the agent files only when it is 1. Nothing is queued: a family that does not file
records its skip reason, and `pending` stays 0.

`<STATE_DIR>/coach/state.json` is version 3:
`{version: 3, families: {<key>: {firstSeen, lastSeen, calls, sessions, kind, lastAction,
lastIssueUrl?, lastTitle?, lastFiledAt?}}, pendingFiling: []}`. The field stays in the format for
compatibility but is always empty; a queue written by an older revision is discarded and reported
as `dropped`, never filed. It is written atomically after every filing. A version-2 ledger is
discarded on load, the report states `ledgerReset: true`, and deduplication relies on the forge.
`report.json` and `report.md` carry the window, session and journal counts, total family count,
selected keys with scores, omitted count, each synthesis call's model and duration, each recorded
outcome with its rule or skip reason, filed URLs, duplicate skips with both the matched and the
created URL, dropped count, and `pending: 0`.
The dashboard's `McpOptimizerStatus` exposes `cycle`, `action` (`filed`, `none`, `capped`,
`deferred`, `failed`), `reason`, `families`, `selected`, `filed`, `dropped`, `pending`, `issues`,
and `cycles`.

A cycle edits no prompt, wrapper, source, session file, or journal record, and writes only
`<STATE_DIR>/coach/` plus the generated provider agent directory the synthesizer peer needs. The
page and worker send no command that starts, stops, or repairs another agent.

Run it by hand from `.devboard`:

```bash
devboard worker mcp-optimizer --repo <checkout> --state-dir <state> --collect --dry-run --json
devboard worker mcp-optimizer --repo <checkout> --state-dir <state> --once [--now <ISO>] --json
```

The MCP optimizer tests seed exactly three command families under `.devboard/.tmp`, inject a
deterministic synthesizer and a stub forge, and proves one synthesis call per family, the filed
title and body sections, the fenced tool definition and allowlist entry, no second filing, a cap
holding a proposal pending, and byte-identical session and journal directories.

## Devboard MCP server

`.devboard/omp/mcp.json` declares `mcpServers.devboard` with `type: "stdio"`. Its command and
arguments contain no absolute path: a small `sh -c` probe resolves the harness in this order, and
the first candidate wins:

1. `DEVBOARD_BIN`, when it names an executable.
2. A harness directory named by `DEVBOARD_HARNESS_DIR`.
3. The checkout's `.devboard`, located from the current directory's git top level, then the
   explicit project root (the preflight's optional argument), then the current directory.
4. The installed prefix `$PI_CODING_AGENT_DIR/..`.
5. `devboard` on `PATH`.

Inside a harness directory the candidates are `bin/devboard`, then `target/release/devboard`,
then `target/debug/devboard`. When nothing resolves — no harness directory yields a candidate and
`PATH` carries no `devboard` — the probe writes exactly one stderr line naming `DEVBOARD_BIN`,
`DEVBOARD_HARNESS_DIR`, `.devboard/bin/devboard`, `.devboard/target/release/devboard`, and
`.devboard/target/debug/devboard`, and the build command `cd .devboard && cargo build`, then exits
127 before any protocol byte. The registered arguments carry no `${...}` placeholder syntax: the
client expands `${NAME}` and `${NAME:-default}` inside an entry's `args` before it spawns, so the
probe uses plain `$NAME` shell variables only. The same order, candidates, and one-line diagnostic
belong to the UI/UX skill's `scripts/preflight.sh`, which names `DEVBOARD_BIN` in its line and
exits 127. The
harness serves the protocol itself as `devboard mcp`; `install.sh` copies the file to
`<host>/.omp/mcp.json` and the launcher installs the same bytes on install and update.

Every ACP peer the dashboard starts also receives an `mcp.json` beside its generated `config.yml`
in `PI_CODING_AGENT_DIR`. That registration names the running harness executable with the `mcp`
argument, so a peer whose cwd is a worktree, a temporary clone, or a host directory starts the
same stdio server with no project `.omp` directory and no module to resolve. An ACP session
ignores on-disk MCP discovery — the client owns the definitions — so the ACP client reads that
`mcp.json` and sends every enabled stdio entry in the `session/new` `mcpServers` list, converting
its `env` map to name/value pairs. A session opened without it has no Devboard tools at all, and a
lifecycle prompt that reads or closes an issue fails at its first call. Model roles, provider
selection, keys, and the peer environment are unchanged.

The server speaks newline-delimited JSON-RPC over stdio. Only JSON-RPC messages reach stdout;
diagnostics go to stderr. It answers `initialize` (protocol version, `serverInfo.name`,
`capabilities.tools`), accepts `notifications/initialized`, answers `tools/list` with the catalog
sorted by name, and answers `tools/call`. An unknown method returns JSON-RPC error `-32601`; an
unknown tool returns an error result without a side effect. It exits cleanly on stdin EOF and
starts no HTTP listener.

Every `tools/call` naming a catalog tool increments that tool's count in
`<stateDir>/mcp/tool-invocations/<repository key>.db`, a SQLite table with one bounded row per
tool name. The key is the 24-hex SHA-256 prefix of the resolved `REPO_DIR`, the same key the
journal and dashboard state use, so peers and the dashboard of one repository share counts while
two repositories that share a harness never mix them. The write happens when the request arrives,
the update is atomic across peer processes, and a failed or damaged counter never fails the tool
call; `getMcpTools` reports the table as the `invocations` map and a missing file as no counts.

### Read tools

|Tool|Inputs|Bounds|
|---|---|---|
|`devboard_status`|none|root, harness, state, branch/upstream/ahead/behind, live dashboard port/pid, version and versionState; no secret|
|`agent_sessions_list`|`since`, `until`, `cwd`, `limit`, `offset`|50 rows default, 200 max, newest first|
|`agent_session_read`|`id`, `offset`, `limit`|50 messages default, 200 max, 64 KiB of text|
|`agent_session_search`|`query`, `limit`|case-insensitive, 100 matches, 200-character snippets|
|`journal_search`|`kind`, `scope`, `since`, `until`, `query`, `limit`|200 records, 64 KiB, newest first|
|`background_agents_list`|none|the live `getAgents` snapshot, or persisted state|
|`background_agent_get`|`id`|the live `getAgent` snapshot, or persisted state|
|`goal_get`|none|the goal document, bounded at 64 KiB|
|`goal_drafts_list`|none|`.devboard/goal-proposals/*.md`|
|`goal_draft_read`|`path`|one draft, bounded at 64 KiB|
|`issues_list`|`state`, `limit`|open and closed issues, 200 rows|
|`issue_get`|`number`|title, bounded body, labels, state, URL|
|`entry_point`|`surface`, `seed`|one repository-relative path, a line inside it, the surface, and the seed|

The ACP session parser, token and cost summation, and tool-error fingerprint are the same module
MCP optimizer reads, so a seeded session reports the same id, relative cwd, totals, cost, tool name, and
error fingerprint through both surfaces. Every truncated response states `truncated: true` and the
next offset where paging exists. Selection stats each transcript and reads its `session` header;
only the newest 1,000 selected transcripts are parsed, and `agent_session_read` resolves the id
from those headers and parses only the matching file, so one read does not cost the corpus.

### Work tools

- `goal_spec_write` accepts the five section bodies and an optional slug, writes exactly
  `<REPO_DIR>/.devboard/goals/<slug>.md` with `## Objective`, `## Success criteria`,
  `## Verification`, `## Boundaries`, and `## Stop conditions` once each in that order, derives a
  lowercase kebab-case slug of at most six words, uses the first free `-2`, `-3`, … suffix, and
  refuses an empty section.
- `goal_draft_file` accepts a repository-relative spec path under `.devboard/goals/`, a one-line
  title of at most 200 characters with no leading heading marker, and an optional repository-relative
  draft under `.devboard/goal-proposals/`. It ensures the exact `goal` label, files the spec's bytes
  as the issue body, reads the issue back, verifies the label and byte equality, and only then
  removes the named draft. A failure names the step and keeps the draft.
- `issue_create` creates one issue with a one-line title, a full Markdown body, and an optional
  label list. It ensures each label before filing and returns the created number, URL, title, and
  labels. `issue_comment` appends one Markdown comment to an existing issue and returns the
  number that received it. Both use the shared forge client and its credential and timeout rules.
- `flow_decisions_register` replaces one Flow session's `decisions.json` with the supplied decision list
  and returns the recorded path and count. `flow_steering_ack` appends the consumed steering ids
  once each to `steering-ack.jsonl` and returns the written and already-recorded ids.
  `flow_checkpoint_record` appends one checkpoint to `checkpoints.jsonl` and returns its id and
  commit; it snapshots the matching `verification.json` command and bounded output into the
  record, so the view can say what actually ran, and `flow_verification_record` replaces
  `verification.json` and returns the recorded status. The session directory must sit under `<STATE_DIR>/flow/`.
- `discover_sheet_stage`, `discover_contribution_stage`, `discover_glossary_stage`,
  `discover_significance_stage`, and `discover_skill_stage` write one Discover agent's staged slice
  under `<REPO_DIR>/.omp/codebase/staging/` and return the path and identity. Publication reads
  exactly those paths.
- `design_release_request` records one cycle's documentation push summary and rationale as
  `<cycle>/release-request.json`; the Design System worker commits and pushes the documents and
  never releases or waits for a release workflow.
- `watchdog_duplicate_record` records one watchdog candidate's duplicate disposition for the
  cycle, and `mcp_optimizer_proposal_skip` records why one MCP optimizer family filed nothing.
  Neither creates or comments on an issue.
- `devboard_land` lands one already-committed branch with `{ branch }` and returns
  `{ ok, mergedCommit, remoteTip, ahead, behind, detail }`. It resolves the integration checkout
  from the server's own `REPO_DIR` and calls the same `land.rs` path as `devboard land`, so a
  caller passes no working directory, manifest path, or package name.
- `issue_close` closes one issue through the repository's forge as `completed` or `not planned` and
  returns the resulting state. Every issue read and write shares one bounded forge client: a
  credential probe or forge command that outlives its deadline (60 seconds by default) fails the
  call with a retryable timeout message instead of leaving it pending. A Gitea read that presents a
  credential the forge refuses with HTTP 401 is retried once without it, so a long-running worker
  whose launcher's token was since rotated away still reads a public repository; the same fallback
  covers a token Gitea accepts for the repository view but refuses at the account probe `/user`,
  because neither answer proves the repository unreadable. A repository that
  needs the credential answers 401 again and the refusal is reported, and a write is never retried
  without it. Only a resolved credential is remembered, so a forge that could not answer is probed
  again by the next call instead of failing this client for its lifetime.
- `verification_run` runs only `test`, `check`, `build`, `typecheck`, or a `verify:<name>` present
  in `.devboard/package.json`, with `.devboard` as cwd, an optional bounded list of existing test
  paths, a 900-second deadline, and at most 16 KiB of captured output. A request that names
  `worktree` runs the check in that `<repo>/.worktree/<name>` worktree's own `.devboard`, whose
  `package.json`, paths, and cwd are the ones the check reads; the name is confined to the
  repository's `.worktree` directory, and a name that escapes it, does not exist, or carries no
  `.devboard` is refused. Without `worktree` the check runs the resolved `.devboard`, which is the
  integration checkout's. It writes the check's complete output to a log unique to that invocation
  and returns that repository-relative path as `log`, then
  publishes the same complete output to `<stateDir>/<check>.log` when the run settles, so two
  concurrent runs never unlink each other's evidence and the 16 KiB `output` bound never shortens it.
  The deadline covers the output reads too and reaps the check's process group, so a descendant that
  inherits the pipes cannot hold the call. Any other check, a path outside `.devboard`, or an
  unknown `verify:<name>` is refused before anything runs.

### Control tools

`background_agent_control` (`start`, `stop`, `set_settings`, `disable_timer`), `issues_control`
(`start`, `pause`, `resume`, `stop`, `check_now`), `lifecycle_control` (`start`, `pause`, `resume`,
`stop`, `start_run` with a repository-relative `adrs/*.md`), `goal_control` (`save`, `create`,
`revise`, `prepare_skills`, `reset_implementation`), and `flow_control` (`create_goal`, `save_goal`,
`start_implementation`, `stop_implementation`) discover the single live dashboard whose `REPO_DIR`
resolves to this repository, delegate to its existing command handling, wait for the resulting
state or event, and return it. They never write a second copy of live state. Zero matches and more
than one match are refused with a message naming the repository and every port found; an action the
dashboard refuses is an error result naming its reason, with no state change.

### Confinement

Every path argument resolves inside `REPO_DIR`, `STATE_DIR`, or the one directory its tool names.
Absolute paths, `..`, and symlinks leaving those roots are refused. The server never executes an
arbitrary shell command, never prints a known secret environment value or a token-shaped string,
never edits a prompt, command wrapper, or source file, never creates a worktree, branch, or commit,
and never applies a label the caller did not name. The one tool that moves published history is
`devboard_land`, which merges and pushes a branch the caller already committed through the same
`land.rs` path as the command and never force-pushes or rewrites a published commit. Read-only tools
leave every file byte-identical, a refused call has no side effect, and an identical call on
unchanged state returns identical JSON except for live timestamps. Every write tool validates its
own arguments against the catalog schema before acting and returns the created or recorded
identity; no tool asks an agent for an answer document to parse later.

`verify:mcp` starts a source dashboard against a throwaway host with a stub forge, stub ACP command,
and seeded sessions, journal, goals, drafts, and issues; speaks JSON-RPC over the declared command;
and proves the catalog, every read, work, write, and control tool, the expected written paths, the
refusals, the caps, the generated peer registration, the installed-package server, and secret
redaction. Its `entry_point` section names the tool, its schema, a repeated seed returning the
same path, two seeds reaching different paths on a two-file pool, a fresh seed that replays, and
a refused unknown surface.


## Issues mode

Issues is the fourth mode in the activity rail, below Goal. Each dashboard controls exactly one
repository: its own `REPO_DIR`. Starting Issues in one checkout's dashboard polls that checkout's
origin open issues and starts one ACP agent for every open, unhandled issue Goal mode does not own,
up to thirty at once. Each issue without the exact `goal` label receives exactly
`/implement-issue <number>`; each `goal`-labeled issue receives exactly
`/implement-goal-issue <number>`. An issue carrying `devboard:goal-mode` belongs to Goal mode's
epic lanes and gets no peer; during the label migration an `epic`-labeled or `devboard-epic`-marked
issue is skipped the same way. A thirty-first ready issue waits in the queue and starts as soon
as a running peer finishes; no peer waits for another to finish. A detached worker
owns the poll loop, the peers, the ledger, the lock, and the activity for one repository, so it
survives a dashboard restart and two repositories never share a worker. No systemd unit, timer, or
machine-level scheduler is involved, and neither starting nor restarting a dashboard starts a
worker.

Start answers before it proves anything: the snapshot it answers with carries `starting: true`, so
the control leaves `Starting…` on that frame instead of waiting out a forge read. The stop proof,
the preflight, and the spawn then run in the dashboard's own task, and the page's next read or the
dashboard's poll carries the outcome. Start proves the facts it needs: a canonical checkout root
that is not a linked worktree, a GitHub `origin`, `omp` and `gh` on `PATH`, the
`/implement-issue` command installed for the operator's omp, and the `/implement-goal-issue`
extension installed beside it. Commands are
discovered in `<REPO_DIR>/.omp/commands/`, `<REPO_DIR>/.omp/agent/commands/`,
`$HOME/.omp/commands/`, and `$HOME/.omp/agent/commands/`; the extension in
`<REPO_DIR>/.omp/extensions/` or `$HOME/.omp/extensions/`. A refusal names the missing file, every
path searched, and `.devboard/install.sh` as the remedy, spawns no peer, and writes no run; it is
published as the snapshot's `startError` and clears `starting`, and the Overview renders it as the
`issues-start-error` alert. Start also requires
`gh api repos/<owner>/<repo> --jq .permissions.push` to return `true`. A live legacy
`devboard-orchestrator` lock is refused too; the harness never stops that process. Issues mode no
longer requires `/implement-all-issues`; that command stays usable by hand outside the mode.

The whole Start preflight has a 20-second deadline. A `gh` probe or preflight that does not settle
is abandoned at that deadline, its child is killed (`SIGTERM`, then `SIGKILL` after 200 ms), and
the published `startError` names the deadline. The in-flight Start task is cleared
from memory, so the next Start runs the preflight again and spawns the worker when it succeeds;
no restart is needed. An operator Stop supersedes an accepted Start that has not spawned yet: that
start is answered `ok` with no worker, its `starting` clears, and its preflight's outcome is never
published.

The worker is spawned detached in its own session from the harness package the server loaded,
with `REPO_DIR` as its working directory. It holds `<REPO_DIR>/.devboard/.tmp/issues/lock`, which
records its pid, argv, state directory, and harness version. A lock whose owner is gone is
reclaimed before a new worker starts; a lock with a live owner is never taken over. A second
dashboard with the same `REPO_DIR` and `STATE_DIR` attaches to that worker. A second dashboard
with the same `REPO_DIR` and another `STATE_DIR` cannot attach and is refused, because the
repo-anchored lock names the live worker. Start after Stop on the same dashboard waits for the
stopping worker to exit and only then spawns; if it still lives at the stop proof deadline, Start
is refused with a message naming it instead of reporting it attached. Concurrent Starts share one
preflight and spawn. Different repositories get independent workers.

Each issue a worker starts carries one claim at
`<REPO_DIR>/.devboard/.tmp/issues/claims/<number>.json`, written after its `run.json` and naming
`number`, the owner's `pid`, its kernel `startTicks`, its `harnessVersion`, and the owning `runId`
— the same id the run directory and its `run.json` carry. A claim blocks a start only while it
proves ownership: an identity claim while `live_identity(pid, startTicks)` holds and that run is
`running`; a legacy claim without `startTicks` only while a live `lock` or `lock.<version>` record
names the same pid and harness version. Any other claim — a recycled pid, a vanished worker, an
ended run — is reclaimed in the pass that wants the issue, and a refused claim closes the run it
opened without starting a peer. A worker start prunes every claim and lock whose owner is provably
dead and leaves a live owner's files byte-identical. The claim leaves in the same pass its run
ends.

The poll is the origin's issues endpoint through the operator's forge credential every 10 seconds,
conditional on the previous `ETag` (`If-None-Match`). A `304` is no change; `403`/`429` honor
`Retry-After` or `X-RateLimit-Reset`. Each read has a 20-second deadline: a stalled `gh` is killed,
the poll records the timeout in `poll.error`, and the next poll runs on schedule instead of
leaving the loop blocked on the abandoned read. Pull requests returned by the endpoint are
excluded, and every issue's labels are part of the poll result. An issue that already has a
running agent never receives a second peer, so a poll while four peers run starts none of them
again. An issue first seen while three peers run gets its own peer on the next poll without
pausing, restarting, or shortening the others. The worker's ledger records which issues a
successful run already handled; it is bookkeeping that decides when a run may start, never a row
or a count on any surface. A handled issue is never retriggered while it stays open; a closed issue
leaves the ledger, so a reopened one is eligible again. A poll with no unhandled open issue starts
no peer and publishes `idle`.

The Open issues list and every row's state come from one forge read: the dashboard's own read of
the origin's open issues. Goal mode's issues are excluded from that list and from its counts: an
issue carrying the exact `devboard:goal-mode` label belongs to Goal mode's epic lanes, so the
Issues worker starts no peer for it and the page hides it. While the label migration runs, an
issue carrying `epic` ignoring case or the `devboard-epic` marker is Goal mode's too. While a page
is reading this resource, or a socket client is connected, it re-reads every 30 seconds
(`DEVBOARD_ISSUES_SYNC_INTERVAL_MS`) and immediately on the first read, and publishes the result
in the snapshot's `sync` field. A page's own poll is what makes it a reading client: the REST
transport keeps no command socket, so a read within one sync interval plus one page poll is the
demand, and the reads a page sends for the issue queue share one
tracker read per interval. That read is the only source of a row: no worker state file, stopped
worker's memory, or ledger entry adds, removes, or re-states one. The `processing` label is the
one forge state that marks a run in progress: a running worker ensures the label exists, adds it
to the issue before its peer starts, and removes it when the run finishes, fails, is abandoned, or
stops. The label marks a run only while the repository's claim proves a live owner by that rule,
so the dashboard strips it from a row no live claim owns: a stopped, killed, or upgraded-away run
never keeps a row running. The pending count is every listed issue without that label; the running
count is every listed issue with it, and the page badge, sidebar entry, overview `Queue` line, and
status bar all read those numbers from the same queue. A failed read freezes the last successful
answer and publishes its error in `sync.error`.

A running issue that no longer appears in the dashboard's read is stopped: the dashboard sends one
`abandon` command for that issue, and the worker records its run `stopped` with no handled entry
and no cooldown. A live worker's own poll never changes the page's rows or counts, even when it
lists a different set; only the dashboard's own fresh read does. With no page reading this
resource and no socket client the dashboard makes no tracker call, and the worker's own poll
still ends a run the moment it sees the issue leave the open list. Every running worker also
reconciles the `processing` label against the repository's live claims: an open issue that
carries the label with no live claim is repaired on the next poll, which covers a killed worker,
a restarted dashboard, and an upgrade that leaves an older worker's state behind. A fresh
dashboard read repairs the same labels before it publishes the queue, so a worker that is stopped
or gone leaves nothing running: the row is served pending, and a clear write that failed is
retried by the next fresh read.

A goal issue is the record of one goal, so its run settles only on a proven close: while the
issue is open it never finishes `succeeded` or `stopped`. A poll that drops an open goal issue
fails the run with a detail naming the issue and its open state, and a close the tracker proves
keeps the cancellation record.

That stop is a cancellation, never a completion. A run closes its own issue through
`issue_close`, which records the closing run beside the issue's state under the worker's state
directory; the worker passes `DEVBOARD_ISSUES_RUN_ID` to each peer so the tool can name it. The
dashboard sends no `abandon` for a run the record names, and the worker applies none: the run
finishes its turn, its own turn-end read proves the issue closed, and it is recorded `succeeded`
with its handled entry, exactly as when a poll never dropped the issue. The record names one run,
so a later run for the same issue is stopped as usual, and it is removed when its run settles.

Session updates stream into the mode, permission requests are auto-approved by the ACP client,
elicitation questions are answered per agent, and every peer closes when its run ends or Stop is
clicked. The agents own every worktree, commit, push, issue closure, and repository mutation; the
worker passes no scope beyond the issue number and never edits code itself.

### The `/implement-issue` contract

`.devboard/prompts/implement-issue.md` holds the whole contract and
`.devboard/omp/commands/implement-issue.md` is its command wrapper: it carries a `description` and
an `argument-hint`, reads the prompt, and passes `$ARGUMENTS` as the issue number. No other
harness file duplicates the contract.

The prompt requires the argument to be exactly one positive integer issue number and refuses a
missing, non-numeric, or multi-token argument before changing anything. It fetches exactly that
one issue and never fetches, surveys, or builds a dependency graph for the rest of the backlog.
It creates and works in one worktree under `<REPO_DIR>/.worktree/` named for the issue, never in
the canonical checkout and never in another agent's worktree, and writes nothing outside
`<REPO_DIR>`. Forge access arrives with the session, which runs no credential preflight: the
dashboard selects the forge, host, project, and credential from the checkout's `origin` and hands
that selection to every tracker tool, so the run issues no credential command and resolves no
harness binary for one. The first tracker tool call is where an unusable credential surfaces, and
its error names the forge, the operation it attempted, and the concrete cause, which the run
reports verbatim as its blocker. The prohibition on discovering a forge host, project, or token
by enumerating the environment or reading credential files still holds, and
`.devboard/prompts/forge-auth.md` states it in full for the prompts that resolve an identity. It
changes only that issue's implementation, tests, and documentation; it may read other issues and
code but never edits, comments on, closes, or reopens another issue.
When the issue declares an open prerequisite (`depends on`, `blocked by`, or a
task-list issue reference), it writes `blocked: #<prerequisite>` as the first stderr line, exits
nonzero, leaves the issue open and unhandled, and never implements the prerequisite in another
agent's place. It is
non-interactive: no `question` tool, no confirmation, no interactive editor, no login prompt. It
lands and publishes with one `devboard land <branch>` call, run from the repository root: the
command fetches the canonical integration line, integrates concurrent changes, rebases the branch
onto a moved tip, resolves nothing by itself, and publishes directly to that line with bounded
retry when a push is rejected. The prompt therefore issues no `git fetch`, `git merge`, `git
rebase`, `git push`, or `git ls-remote` of its own, and the command's own output is the proof:
`merged <sha>`, `remote <upstream> <sha> verified`, and `ahead 0 behind 0`, printed once and never
re-derived with a status readback or a ref probe. A rebase the command cannot apply cleanly is
aborted with its conflict paths named, and that is the one landing step the agent finishes by hand
in its worktree before calling the command again; a `rebased` line means the branch landed on a base
it was not verified against, so the agent reruns the checks the change needs once and reports their
verdict. It never creates a pull request or merge request and never force-pushes. It closes the
issue only after the verified line names the merged commit and the required checks pass, and puts
the revision and the verification evidence in the final response.
A proven duplicate, invalid, or already-fixed issue is closed with evidence and without committing
unrelated work. A successful agent removes only the worktree and branch it created; a failed or
blocked agent leaves its worktree in place and reports its path.

A goal label keeps its goal-mode implementation contract: every goal-labeled issue runs
`/implement-goal-issue <number>` concurrently with the rest. For every origin the command reads the
issue through the repository's forge, and the emitted goal prompt closes it through the Devboard
MCP `issue_close` tool with that issue number and `reason` `completed`. That tool records the
closing run, so a finished goal run settles `succeeded` instead of being read as an operator's
cancellation, and the prompt names no other tracker write. A GitLab goal issue is refused with
that reason. A `devboard:goal-mode` issue is Goal mode's instead: the Issues worker skips it even
when it also carries `goal`, and Goal mode's epic lanes implement it.

### Per-agent state, lifecycle, and history

Each agent has its own run directory, `run.json`, `activity.json`, first-stderr line, question,
ACP child record, and retry gate keyed by issue number. No agent shares a run record or question
slot with another. The published state carries `agents`, one entry per running issue with `runId`,
`issueNumber`, `title`, `startedAt`, `question`, and `acp`; `title` is the issue title the run
started with, so a row whose issue has already left the open queue still names it, and a record
written before the field was kept parses without it. The worker's own queue document carries each
issue's `handled`, last handling `runId`, and `agentRunId` for its bookkeeping, never for the Open
issues snapshot; and `cooldowns` maps an issue number to its ISO 8601 retry
time. A failed agent finishes its run as `failed` with its first stderr line, leaves its issue
open and unhandled, and writes only its own cooldown. A clean ACP turn is not proof of work: a
refused slash command still ends the turn normally, so before a run can succeed the worker asks the
tracker for that issue's state. Only an issue the tracker now reports closed finishes as
`succeeded`, records only its issue as handled, and does not touch another issue. An issue still
open after its turn gets up to four follow-up turns on the same peer, because nothing else prompts
an ACP session again: a peer that yielded to a long background job — a full-suite
`verification_run` can wait many minutes — reads that job's result in the next turn and closes its
issue instead of leaving landed work unhandled. When the issue is still open after the last
follow-up turn, or its state cannot be read, the run finishes as `failed` with a cooldown and
stays unhandled. A peer can also stop answering without ever ending its turn — a model call or
tool that never returns — so a run that produces no activity, stderr, question, or turn end for
thirty minutes is verified and settled the same way: a close that landed meanwhile is a success,
and an issue the tracker still reports open finishes `failed` naming `<issue>` and its open state
instead of sitting `running` indefinitely. A verification error names its issue; when a later poll
no longer lists that issue, the error clears, so the Overview never keeps claiming a closed issue
is open. The
five-minute cooldown remains: an issue in cooldown is retried when it expires, and other issues
keep running and start normally.

A start the resource governor defers is never a failure: the issue stays queued, the deferral is
recorded with its reason under `<STATE_DIR>/resources/`, and the Overview states it in
`data-testid="issues-deferral"` as
`issue #<n> deferred: <A> agent peer(s) already run at the cap of <C> (<starter> <count>, ...); the start is deferred`.
`<C>` is the effective saved cap, `<A>` is the number of live cap slots, and each `<starter>`
is the starter name recorded on the slots that starter created. Groups are ordered by count
descending, then starter name ascending, and the counts sum to `<A>`. A Discover start is outside
the cap: it is admitted while every cap slot is held, never records a cap deferral, and its live
peer is counted separately as the exempt count, so it is never named in `<A>` or a group. The
memory reserve still defers a Discover start like any other start. The same grouping answers
each family's agent-page `peers` count, so the line and the page name one set of live peers.
That line is the deferral in force, not a message: the worker recomputes it on every pass and
drops it as soon as no start is deferred — a peer ends, the queue empties, or the worker pauses or stops — so the Overview never
keeps claiming peers that no longer run. A deferral-shaped value an older harness left in
`notice` is never rendered as a notice. Operator feedback keeps its own
`data-testid="issues-notice"` line.

A pass that starts none of the issues another proven live worker holds publishes
`<count> queued issue(s) are claimed by harness <version> (pid <pid>), ...; the start is deferred`.
`<count>` is the number of queued issues those holders claim, each holder is named once with the
harness version its own worker state records — the run record for an identity claim, the lock for
a legacy one — and holders are sorted by pid ascending. A pass with no start and no proven foreign
claim publishes no deferral line, and every pending issue held by a proven holder settles lifecycle
`idle` without `failed`.

`Check now` clears every cooldown and polls immediately; while paused it writes a notice and polls
nothing. Lifecycle is `running` while any peer runs, `pausing` while paused with any peer,
`paused` when paused with none, `failed` when enabled and unpaused with no peer and an unhandled
issue still cooling down, `idle` when enabled and unpaused with no peer and no unhandled issue,
and `stopped` after Stop. Pause, Resume, Check now, and Stop apply to the whole fleet. Pause starts
no peer and no poll and lets every peer finish. Stop closes every peer, records every active run as
`stopped`, leaves every captured issue unhandled, writes no cooldown, releases the lock, and stops
the ticker; no peer survives Stop. A fresh worker start terminates every ACP child the previous
state recorded when `/proc` proves the process is that child, closes every interrupted run as
`stopped`, clears `agents`, and starts no peer from stale state.

State, ledger, runs, and activity live under `<STATE_DIR>/issues/<repoKey(REPO_DIR)>/`:
`state.json` is atomic, `ledger.json` records handled numbers with the run id,
`runs/<runId>/run.json` and `runs/<runId>/activity.json` keep the newest 50 finished runs plus
every currently running run, and `control/` carries dashboard commands as atomically renamed
files. Each run's activity is persisted before the dashboard can read it, bounded at the first of
1,000 entries or 1 MiB with the trimmed marker, and is never merged with another run's activity.
On connect, the bridge replays `issuesState` and then one `issuesActivity` with `replay: true` for
every running agent, so a dashboard connecting mid-flight sees every agent and all its output. The
replay reaches the page that asked and no other page. A `GET /issues` read replays the newest
lines of every running agent to its own page — at most 100 lines and 16 KiB per agent — which is how
a page heals an output pane whose delta a hidden or failed poll missed. A read is polled every two
seconds, while a whole log reaches 1 MiB: replaying every running agent's log made one read 8 MB
on a dashboard with eight running agents, and the page's parse and render of every line delayed
the answer to an operator's Stop past its one-second budget. A run's whole log is that run's own
read (`GET /issues/runs/<runId>`), which a live agent's page follows. An operator action's answer,
a Start included, carries the state document alone: one run's
activity reaches 1 MiB, so replaying every running agent's log inside an action's answer made one
Start's response 32 MB on a dashboard with sixteen running agents. That answer restates the
projection the bridge already published, with the Start facts the action changed, so no action's
answer rebuilds the projection inside the request: a rebuild reads every worker document the
checkout ever wrote, one per harness version it ran, and the measured read of sixty such documents
was hundreds of milliseconds on the tick's 250 ms cadence. The bridge also parses a state document
once per content change, so rebuilding an unchanged tree costs one `stat` per document rather than
one parse. The state document version is 2; the parser still accepts version 1, loading it with
empty `agents`, `cooldowns` populated from its `goalCooldowns`, and its queue, labels, ledger, and
runs intact. A damaged state file is renamed aside and never prevents the mode from opening.

The worker records the harness version it loaded, its pid, and its argv; a mismatched dashboard
shows a notice and never kills the worker, and the state records each ACP child's pid, argv, and
cwd so Stop or a fresh Start can terminate a proven orphan. The state also records why it stopped
claiming work (`pauseSource: "operator"` for a Pause, `"drain"` for a newer version's takeover)
and each run summary's owning `harnessVersion` and `workerPid`; both fields are optional, so a
document from an earlier harness still loads, and a summary without them is attributed from its
`run.json`. `workers/<version>/drain.json` records the dashboard's automatic drain for a worker
whose harness predates the pause source; it is honoured only for the pid it names, so a later
worker of the same version never inherits the drain. The first worker to find no repo-keyed
ledger imports handled numbers from `<STATE_DIR>/orchestrator/state.json` and `ledger.json` when
the legacy state parses and its `root` resolves to this `REPO_DIR`. A missing, damaged, or
mismatched legacy file is ignored. The legacy files are otherwise left untouched.

An already-installed legacy unit is removed by hand, once:

```bash
systemctl --user disable --now devboard-orchestrator.service
rm -f ~/.config/systemd/user/devboard-orchestrator.service
rm -f ~/.config/systemd/user/default.target.wants/devboard-orchestrator.service
systemctl --user daemon-reload
```

### The Agents surface

The Issues sidebar has no `Agents` entry and the Overview has no Open Agents control; the command
palette lists `open.issues.agents` in the `Workspace` group with the title `Open Agents` and opens
the tab from any mode.

The tab is `{ id: "agents", kind: "agents", resourceId: "agents", title: "Agents" }` and is
restored after a reload. The page renders `data-testid="issues-agents-page"` with a page header
`data-testid="issues-agents-header"` that carries the repository, the running count
`data-testid="issues-agents-count"`, and, when any agent is blocked, a warning badge
`data-testid="issues-agents-asking"` with the aggregate `<n> need answers`. With no active agent it
renders `data-testid="issues-agents-empty"` and an `Open Overview` control
`data-testid="issues-agents-overview"` instead of the grid.

The grid `data-testid="issues-agents"` holds one card per running agent, sorted by issue number
ascending. Each card has `data-testid="issues-agent"`, `data-issue`, `data-run`, `data-status`, and
`data-asked` while its agent waits for an answer; its head shows the issue number linked to its
tracker URL while the queue lists the issue and as plain text without an `href` otherwise, plus
the `Focus` control, and it does not repeat the fleet's status or waiting state as
a badge. Below it the issue title reserves two lines, then one compact elapsed and started-time
line whose tooltip carries the exact timestamp. Cards in one grid row share a height. The run id
appears in the Focus tab, not on the card. Every card renders the newest lines of its agent's
streamed output in `data-testid="issues-agent-activity"` with `data-run`, under the `Latest
activity` label; the log scrolls, follows its newest line while the operator is at the bottom, and
stays put when scrolled back. A state read carries at most the newest 100 lines or 16 KiB of each
running agent, so the card's window is that preview; the run's whole log is its own read. It is
64px on a waiting card and fills the remaining card body otherwise. A pending question renders
inside only that agent's card as `data-testid="issues-agent-question"` with `data-run`, its
options with a recommended marker, and a free-text answer. The controls are
`data-testid="issues-agent-choice"`,
`data-testid="issues-agent-answer-input"`, and `data-testid="issues-agent-answer-submit"`, each
carrying `data-run`. Answering sends `{ type: "answerIssues", runId, id, value }`; only the agent
with that run id receives the value, only its question clears, and a missing or unknown run id is
refused with an error that reaches no peer. Two agents asking at once keep two independent
questions.

Activating a card (its `Focus` control) opens
`{ id: "agent:<runId>", kind: "agent", resourceId: <runId>, title: "#<issue> <title>" }`, rendering
`data-testid="issues-agent-focus"` with `data-testid="issues-agent-focus-status"`, that run's
whole log from its own read in `data-testid="issues-agent-focus-activity"`, its question in
`data-testid="issues-agent-focus-question"`, and `data-testid="issues-agent-focus-close"`. The
output panel header names its run once: a `Run` label, the identifier as a `.code-chip` in
`data-testid="issues-agent-focus-run-id"` (capped at 220px; the full id is in its `title`), and
`data-testid="issues-agent-focus-run-started"` reading `Started <relative time>` with the ISO
start in its `title`. The start time comes from the live agent and falls back to run history; a
missing timestamp renders no age. The header carries no bare `panel__subtitle` run id and no
second status badge. The focus tab survives a reload while the run is active. After the run ends,
a restored focus tab shows that run's final status and activity from run history, or a clear
no-longer-available state linking to Runs when the run has been pruned.

The Overview keeps the Start, Pause, Resume, Stop, and Check now controls, the poll and worker
facts, and `data-testid="issues-overview"`. It shows the running-agent count as
`data-testid="issues-running-agents"`, the pending count, the number of issues in cooldown and the
earliest cooldown time as `data-testid="issues-cooldowns"`. The left column holds the Automation
panel and, directly after it, the running agents in
`data-testid="issues-agent-summary"`: one row per agent carrying `data-run` and `data-issue`,
sorted by issue number, with `aria-current="true"` on
the selected agent, the issue title, a `needs answer` badge while it asks, and its elapsed time.
The title is the tracker's own while the open queue lists the issue, else the title its run
started with, so a run that closed its own issue still names the row after the queue drops it.
The row's issue number is a tracker link (`data-testid="issues-agent-row-issue"`, opening the
issue URL from the queue in a new tab) while the queue lists the issue and plain text without an
`href` once it does not, next to a control that selects the agent's output.
The running-agent panel header carries an aggregate `data-testid="issues-overview-asking"` warning
badge (`<n> needs answer` or `<n> need answers`) only while at least one agent waits; the fleet
count is not repeated in that header because the Automation panel states it.
Each row also carries `data-testid="issues-close-issue"` with `data-issue`; it closes that issue on
the tracker as `not planned` and stops the agent working it at once, so the run leaves the panel
and the issue leaves the open queue. A refused or failed closure leaves the issue open and its run
working, reports the reason as an error notification, and releases that row's control at once so
it takes a retry; a stalled credential probe or `gh`/`glab` close fails at its 60-second deadline
with that timeout as the reason instead of leaving the control pending; a successful one reports
`Closed issue #<number>.` and disables the control until the queue drops the issue.
The right column renders the newest lines of the selected agent's output in
`data-testid="issues-overview-output"` with `data-run`, that preview in
`data-testid="issues-overview-activity"`, and its question in
`data-testid="issues-overview-question"`. The first agent is selected by default, the row's select
control switches the output, and the pane falls back to the first live agent when the selected run
ends; the overview list selects instead of opening a tab. The queue lists exactly the open issues the forge
read returned, each with its `goal` badge and its `processing` state, and shows a running marker
only for an issue whose labels carry `processing`; no handled badge, run id, or worker state adds a
row or a marker. The Runs page lists every run with its status and issue,
and a run's detail shows only that run's activity. The status bar's issues indicator reports the
family's running work rather than an older member's drain: `issues working (N)` counts running
agents across every attached worker, and neither the label nor its accessible name or title says
`pausing` or `drain` while a newer worker takes over; an operator's Pause still reads
`issues pausing`. Each running task names its owning worker's harness version on the Overview row,
the Agents card, and the run detail, so granular version migration is visible at all times and a
known version never reads `unknown`. Activating the indicator opens the
Issues Overview from whichever Issues surface was open, so a click always lands on the automation
state it reports.

## Draft goals and proposed goals

The Issues sidebar carries `Draft goals` after `Issues`, with `data-command="open.issues.drafts"`
and `data-testid="open-issues-drafts"`. It trails the number of listed drafts, its accessible
name names the Issues mode and the `Alt+2` shortcut, and the command palette lists it under the
same command id. Opening it renders `data-testid="issues-drafts"`: every regular `.md` file
directly under `<REPO_DIR>/.devboard/goal-proposals/`, sorted by filename, each with
`data-testid="issues-draft"` and `data-path` holding the repository-relative path, its filename,
and its first Markdown heading. An empty directory replaces the two-column body with one
full-width Proposed goals panel whose centered state (`data-testid="issues-drafts-empty"`) reads
`No drafts yet` and explains the creation paths; no empty detail column is rendered. While drafts
exist but none is selected, the detail column carries the centered `No draft selected` state
(`data-testid="issues-drafts-selection"`).

The list header carries a `New goal` control (`data-testid="issues-draft-new"`,
`data-command="issues.draft.new"`); the command palette lists the same id, opens the Draft goals
page, and opens the popover. Activating the control opens
`data-testid="issues-draft-new-popover"` under the header and writes nothing. The popover holds
one instructions field (`issues-draft-new-input`), a submit control (`issues-draft-new-submit`),
and Cancel (`issues-draft-new-cancel`); Escape and Cancel close it without writing a draft or
starting a peer. One submit posts `{ "report": <instructions> }` with no captured page context to
`POST /goal-proposals`, so exactly one draft lands with the heading, the line
`> Unprocessed draft. ...`, the instructions verbatim, and a `## Captured UI context` section that
states `No page context was captured.`; it invents no route, element, viewport, visible text, or
DOM excerpt. Naming, the exclusive create, and the `-2`, `-3`, … suffix are the report panel's. A
whitespace-only input submits nothing.

When no elaboration runs, the page sends exactly one `startGoalDraft` for the written path after
the write, so `/goal-draft <repository-relative path>` starts at once and the popover closes with
the new draft selected in `issues-draft-detail`, its `running` state, its activity, and
`issues-draft-stop`; a question for it renders in `issues-draft-question` and its answer reaches
only that peer. When another elaboration is already running, the submit still writes and selects
the draft but starts nothing: the new draft's start control is disabled with the running
elaboration named as its blocker, and it becomes startable once that run ends, with no queued
start. A write the server refuses leaves no draft and no peer and shows the server's reason in
`issues-draft-new-error` while the popover and instructions stay; a start the server refuses after
the write keeps the draft listed, selected, and startable, and shows that reason in the detail. A
double submit while the write or start is pending produces one draft and one peer. Creation never
runs `gh`, files an issue, creates a worktree or branch, or writes a goal spec; only the draft file
is created. The report panel's `Goal` action and the path that opens a draft and starts it from
its row are unchanged.

Selecting one opens `data-testid="issues-draft-detail"`: the header carries the draft's file name,
the state badge for this draft's run only (absent while the run is `idle`) and, while this draft
runs, `issues-draft-stop` (`issues.draft.stop`). Starting an elaboration is the row's job: each
row carries its own `data-status`, renders that state as text, and has its own
`issues-draft-row-start` control (`issues.draft.start`); the detail does not repeat it. Starting
a draft from its row selects that draft before the start is sent, so `issues-draft-detail`
switches to it and the `issues-draft-activity` stream on screen belongs to the goal just started.
A row whose elaboration waits for an answer carries `data-question="true"` and renders a warning
`answer` badge (`issues-draft-waiting`) so the wait is visible without opening that draft;
answering clears both. The body reads the proposal before the
`## Captured UI context` marker, then the activity stream in `issues-draft-activity` once a run
exists; the captured UI context itself is not shown. A pending elaboration question
(`issues-draft-question`) renders above the proposal, with `issues-draft-choice`,
`issues-draft-answer-input`, and `issues-draft-answer-submit`. Selecting another draft switches the
detail to that path's own state, activity, and question, and reselecting the first restores its
transcript and still-pending question. The detail refreshes when the page opens, after the report
panel writes a draft through `POST /goal-proposals`, after an elaboration finishes or stops,
and when a listed draft disappears. The page polls the list every two seconds while it is mounted,
so an external deletion is visible without a reload, and the report panel's write broadcast
reaches an open page immediately. That poll is the whole read path: a detail read is one file
under the drafts directory and answers on its own request handle, and a request handle never joins
the list a publish replays to, so polling, opening, and starting drafts for hours leaves a start's
own cost flat. A browser reload restores the Draft goals page and the selected path; when the file
no longer exists, the page opens the list.

The read path accepts only `.devboard/goal-proposals/<name>.md`: an absolute path, `..`, a nested
path, a directory, a missing file, or a symlink whose real path leaves the drafts directory is
refused with a visible error, and nothing outside the directory is read. The list never follows
symlinks.

Every row also carries a delete control (`issues-draft-row-delete`, `issues.draft.delete`) beside
its Start control. Activating it opens `issues-draft-delete-confirmation` naming the draft and the
directory it leaves; Cancel closes the dialog without writing anything, and the confirm control
(`issues.draft.delete.confirm`) sends `deleteGoalDraft` for that path. The row leaves only when
the server's republished list arrives, so a refusal leaves the draft listed and its reason arrives
as a server error notification. The server unlinks the draft and its recorded run, then
republishes the list to every client; deleting the open draft clears the selection to the
`No draft selected` state, and every other draft keeps its own run state. A draft whose
elaboration is live or still closing stays listed: its delete control is disabled with
`This draft is being elaborated.` as its title, and a command that reaches that state anyway is
refused with the same reason. Deletion files nothing, runs no `gh`, and starts no peer.

Every draft may elaborate at the same time; there is no concurrency cap beyond the repository's
own draft files. Starting a draft spawns exactly one ACP peer with `AGENT_COMMAND --no-skills` in
`REPO_DIR`, opens one session, and sends exactly `/goal-draft <repository-relative path>`. The
elaboration reads the repository directly and names no skill, so the flag keeps OMP from
discovering the host's skills; their background description compression would otherwise log a
warning the watchdog files. Each path has at most one live peer: a start for a path already
running is refused with `This draft is being elaborated.` and starts no second peer. While a draft
runs, only its own row shows the disabled start control, whose title is
`This draft is being elaborated.`; every other draft stays startable. Each peer's activity streams
only into its own run's `issues-draft-activity`, its `ask` question renders only for that
draft, and an answer goes only to the addressed draft's peer; an answer for a draft with no
pending question is refused without reaching any peer. An answer's reply carries that draft's run
state once its owner records the answer — normally within the owner's 200 ms tick — so the page
clears the question from the reply instead of waiting for its next list poll; when the owner has not
recorded it within 700 ms the reply carries no state and the page's poll reports it. Stop closes
only the selected draft's peer, records `stopped`, keeps that draft, and leaves every other
elaboration running. A successful or
failed run closes only its own peer before recording `succeeded` or `failed`; a failed peer keeps
its draft, shows its error there, and accepts a retry as a new peer. A successful completion
removes its draft from the list when the agent deleted the file, without clearing another draft's
state. Browser reload and reconnect replay every draft's own run state, activity, and
pending question.

The peers are not held by the server process. One detached owner process per draft carries each
running elaboration, persists its run under `STATE_DIR`, and consumes that draft's answer and Stop
commands. A live owner survives any dashboard exit, abrupt or not, and the next dashboard adopts
that same owner, peer, prompt, activity, and pending question without a reload handoff; the reload
control still writes a handoff hint, but adoption never depends on it. An answer or Stop after the
exit reaches the original peer for its own draft, and no second peer or second question appears.

When a run's owner is really gone, the dashboard that supervises the drafts gives it exactly one
automatic restart from the same draft: it starts one new owner and keeps the run's recorded
activity as the prefix of the new activity. The run stays `running` across that restart, and no
client starts it. A question the dead owner had pending is dropped by that restart and recorded in
activity, because the new peer never asked it; an answer that reaches an owner whose peer no longer
holds the question it names clears the question and records that it was ignored, rather than
keeping the page's control over an answer that can never apply. A run that cannot continue records
the actual cause and leaves its draft listed and startable: `The elaboration owner did not start.`
when no owner ever claims the run, and `The elaboration owner exited before it finished.` when the
owner, or its one automatic restart, exits before the elaboration finishes. A `running` record whose
draft file is gone starts no owner and records the same `No draft at <path>.` message a start
refusal uses, and nothing claims a server exit that did not happen.

`.devboard/prompts/goal-draft.md` is the elaboration contract and
`.devboard/omp/commands/goal-draft.md` its command wrapper, which reads the prompt and passes
`$ARGUMENTS` as the draft path; `install.sh` installs the wrapper into the host's `.omp/commands/`.
The prompt requires repository research before questions, then an `ask` interview with exactly one
question per call, three mutually exclusive options with concrete descriptions and exactly one
recommended, and forbids questions about effort, cost, time, token budget, or attempt caps. The
finalized spec contains exactly `## Objective`, `## Success criteria`, `## Verification`,
`## Boundaries`, and `## Stop conditions`, in that order, with binary success criteria and exact
verification commands or actions.

The spec is written to `<REPO_DIR>/.devboard/goals/<slug>.md`: lowercase kebab-case, at most six
words, and an existing filename is never overwritten (`-2`, `-3`, …). The elaboration agent
creates no other file except that spec and the draft removal, starts no implementation, and does
not enter goal mode. It files the spec's bytes verbatim, as a body file, as an open issue in the
checkout's `origin` (never the harness repository unless that is the origin), with a one-line title
bounded to 200 characters and the exact `goal` label, creating the label first when it is missing.
Every tracker command goes through `<devboard> forge-auth exec --required write`, with
`<devboard>` the absolute harness binary the run resolves once per session as
`.devboard/prompts/forge-auth.md` states. After filing it reads the issue back with
`gh issue view <number> --json number,url,labels,body`; only
when the `goal` label is present and the body equals the spec file may it delete the draft. A
failed label creation, issue creation, or verification leaves the draft in place and reports the
failure and any created issue URL. A successful completion removes the draft from the list, keeps
the spec under `.devboard/goals/`, and the next Issues poll lists the new open issue with its
`goal` badge.

The Open issues list shows every open issue one forge read returns except Goal mode's, each with
its `goal` badge and its `processing` state, so an issue closed in the forge disappears there
without waiting for the worker and the worker's own poll can never add, remove, or restate a row.
Every open, unhandled issue Goal mode does not own gets its own concurrent peer: non-goal issues
are prompted with exactly `/implement-issue <number>`, goal issues with exactly
`/implement-goal-issue <number>`. Each has its
own run record, activity, and question slot. The snapshot publishes
`agents: [{ runId, issueNumber, title, startedAt, question, acp }]`, so the Agents page, the
Overview, and the Runs page address each agent by issue number and run id while several are
active, and an answer carries that `runId` so it routes only to its peer.

`.devboard/extensions/implement-goal-issue.ts` implements the command and
`.devboard/omp/extensions/implement-goal-issue.ts` is its host-side re-export copied by
`install.sh`. It accepts one issue number and refuses a missing number, a missing issue, an issue
without the exact `goal` label, or an existing goal in the session. It creates one worktree and
branch under `.worktree/`, activates the `goal` tool, and calls the `goal` create operation with
the fetched issue body verbatim as the objective: no distillation, no section filtering, and no
appended requirements. It then implements the body, verifies every criterion through the product
surface, merges into `main` with conflict integration and retry, pushes `main` to origin, removes
the worktree and branch, and closes the issue only after the push through the Devboard MCP
`issue_close` tool with `reason` `completed`. That close records the closing run, so the finished
goal run settles `succeeded` instead of reading as an operator's cancellation. The command's
prompt carries no forge CLI or forge API write of its own.

Pause lets every active peer finish, then reports `paused` and starts no new peer or poll.
Resume polls immediately. Stop closes every peer, records every active run as `stopped`, leaves
every issue unhandled, releases the lock, and writes no cooldown. An enabled worker that vanishes
without a Stop or Pause is replaced on its own within one supervisor tick: the dashboard sees no
live lock for a state that is still `enabled`, not paused, and not `stopped`, and starts the same
repository and version again. An operator Stop or Pause is never overridden; the dashboard
remembers the explicit decision until the next Start. A vanished worker's stale lock is reclaimed
by its replacement, and one failed restart attempt is retried after a quiet period. A successful
run records only its issue as handled in the ledger once the tracker reports it closed; an open
issue after a clean
turn, or a failed state lookup, records `failed` and gates only that issue for five minutes,
leaving it open and unhandled. A failed run records its first stderr line. An issue closed by its
agent leaves the queue on the next poll.

## Auto Scout

Auto Scout is the `scout` descriptor in the shared background-agent contract. The Devboard sidebar
entry `open-devboard-scout` opens the shared `agent-page` with `data-agent="scout"`; opening,
selecting, restoring, or reloading a tab starts no worker, scan, or lock. Opening the page reads
the forge through the shared dashboard reader, so a closure reaches the table within the
60-second interval even while the worker is stopped, and asks an already attached worker for its
own fresh read; a stopped worker is left stopped and receives no command. The page shows the
shared lifecycle, last-read clock, cadence, limits, filed-issues table, and detail panel described
above, plus `scout-activity` for the current or newest scan. The page also shows `agent-error` for
the last error and `agent-sync-error` for a failed forge read. A read the forge never answered — a
refused or reset connection, a `5xx`, a timeout, or another transport failure — spends the retry
schedule and keeps its reason in `agent-sync-error` alone: it raises no `agent-error`, because that
error notification files a board issue back into the forge that is down. A refusal the forge
answered, such as an unusable credential or a missing repository, still raises `agent-error`. A
fresh worker that inherits a scan the previous worker left `running` closes that scan in its
record as failed with the cause, and raises no `agent-error`: the interruption belongs to the
worker that exited, not to the worker that starts, and an error notification is never the recovery
of a scan the running worker never began.

There is no review path. While a worker runs, each scan turn describes the complete survey and lets
the agent file its own accepted items: every recommendation scored 4 or 5 is created as a GitHub
issue in the host `origin` through the Devboard MCP `issue_create` tool with the exact `scout`
label, in the same turn. The worker reads the tool's records and re-reads the forge; it never asks
for, reads, parses, or corrects a `recommendations.json` answer, and a tool error is recorded in
scan activity without a second turn. `approveScout`, `draftScoutGoal`, and `rejectScout` are not
accepted commands. Stop keeps the filed rows and the limits; the next Start reads the forge and
scans again.

Auto Scout's Start preflight uses the same 20-second deadline as Issues mode: a `gh` permission
probe that does not settle is killed at the deadline, Start answers a bounded refusal naming it,
and the cleared task lets the next Start run the preflight again and spawn the worker. A Gitea
origin is read through the shared Gitea client instead: the preflight asks
`/api/v1/repos/<owner>/<name>` for the token's permissions, reports the request and its bound when
the read stalls, and retries a fast transient refusal within the same deadline. A stalled read is
latency: it stays on the card as Auto Scout's notice, not its error, so the page raises no error
notification and files no board issue against the forge already behind.

Auto Scout's persisted settings live at
`<STATE_DIR>/scout/<repoKey(REPO_DIR)>/settings.json` and carry `maxPerHour`, `maxPending`,
and `intervalMinutes`. Empty limits remove that constraint. `maxPerHour` counts every Auto Scout
issue whose creation time is inside a rolling 60-minute window, in any state; `maxPending` counts
every open `scout` issue. One scan requests at most the smaller room, or 100 when both are
unlimited. A zero batch starts no scan; the next attempt is the earlier of the next 60-second read
and the moment the oldest hourly entry expires. A scan that files fewer items than requested is a
normal shortfall, recorded in scan activity, never a failure. The scan prompt states both caps and
the requested count, and the agent enforces them by reading the issue list through the MCP read
tools. After the turn the worker re-reads every `scout` issue; a failed read keeps the last known
rows and blocks filing until a read succeeds. The 60-second read and its 30-second bound are
unchanged.

### Significance and provenance

Every recommendation carries an integer `significance` from 1 to 5 and a non-empty
`significanceReason`. The prompt states the rubric, and the agent files only items scoring 4 or 5.
Each filed issue carries the exact `scout` label, no title prefix, and a body with category,
summary, impact, significance, evidence, proposed change, files, and acceptance criteria.
Detection, dedupe, title normalization, bodies, labels, ledger dispositions, and existing issue
URLs are unchanged by the shared control plane. No scan answer file is requested or written.

A scan never files a title whose normalized form matches any existing Auto Scout issue in any
state, any open issue title, or any draft goal heading. The agent reads those titles through
`issues_list` and `issue_get`; a duplicate is skipped and consumes no cap slot.

An open issue is `pending`; a closed issue is `implemented` regardless of `stateReason`; a
reopened issue returns to `pending` on the next read. For an implemented issue the worker first
reads the checkout: every commit whose landed subject ends with `(#<number>)` names the issue, and
the earliest published release containing any of them is the exact shipped version. That local
answer outranks the forge and is re-read on every sync while the version is blank, so a release
published later fills the row without waiting out the negative backoff. When the checkout names
none, the worker resolves the commit that shipped it from the forge — the close entry's commit
when present, otherwise the `commit_ref` entries of earlier commits whose message names the issue,
otherwise every 7–40 character hex token of the newest comments, most recent first — to one
unambiguous full commit through the checkout or the forge. Each candidate is verified rather than
trusted: comment prose carries fingerprints, process ids, and epoch stamps that look like a SHA, so
a candidate the forge reports as no such commit is skipped and the next one is tried, up to twelve
candidates per issue. The first commit that resolves and appears in a published release decides
the version. It then selects the earliest published release tag whose history contains that
commit, ordered by `publishedAt` and breaking ties by tag name. A tag the checkout already carries
answers containment offline; a release the checkout has not fetched is compared on the forge, so a
host without local release tags still reports the version. A closed issue that names no commit at
all — an API close records none, and a commit message that omits the issue number leaves the
timeline empty — reports the release published closest to its close: the newest release published
at or before the close, restricted to releases published after the issue was filed, and otherwise
the earliest release published after the close. That fallback is an approximation: an issue closed
long after the release that fixed it reports the newest release published before that close. The
row shows `—` when a resolved commit has no published release yet, or when no commit resolves and
no release falls after the filing; a release published later fills a blank version on the next
read. A commit message names its issue with a trailing `(#<number>)`, which is both the forge's
exact link and the checkout's landed reference.

### Periodic check

While started, the worker reads every `scout` issue and every published release every 60 seconds,
and immediately on Start; the table, states, and versions reflect a change within one interval. Both
forges answer the labelled set — the GitHub read passes `--label scout` and the Gitea read sends
`labels=scout` — so one sync costs a page per page of matches instead of a walk of the whole issue
history; a forge that ignores the filter is filtered again client-side. One
periodic read, including every `gh` child it starts and the release resolution that follows it, is
bounded to 30 seconds; a read that does not finish inside that bound is latency, not a transport
failure. Its requests were still in flight, so the last read's rows and success time still stand:
the worker keeps them, records no reason, reads as `stale`, and reads again on the 60-second
cadence. A slow forge therefore never spends the retry schedule, never writes `agent-sync-error`,
and never raises the error notification that files a board issue against a forge already behind. A
closed issue whose version does not resolve is attempted at most
once every six hours, and a newly published release retries every unresolved row at once. Each
attempt records its time and, when it fails, the reason on the row; the rows that have waited
longest are attempted first, and the whole resolution shares the read's deadline, so a stubborn
issue cannot hold `syncing` and starve the remaining rows or the next scan. A transport read
failure — a refused or reset connection, a `5xx` answer, or an unclassified error — keeps the last
known rows and the last success time, records no reason, reads as `stale`, and retries after 1, 2,
4, and 8 seconds; only the fifth consecutive transport failure writes that
attempt's reason to `agent-sync-error`, after which the next attempt waits the 60-second cadence. A
permanent failure (unusable credentials, a missing repository, a malformed answer, or missing forge
configuration) surfaces on the first attempt; a Gitea 401 refusal is the exception above and
spends the retry schedule first. The reason clears on the next successful read, and a
failed read names the forge, never GitHub, so a Gitea failure never claims a GitHub read. Opening
the page retries at
once: each open reads the forge through the shared dashboard reader when its interval allows and
asks the attached worker for its own read, shared across clients inside a five-second window, so a
recovery no longer waits out the 60-second interval; Start still reads immediately, and a stopped
worker is never started by a page yet its table still shows a closure. Filing stays blocked until a
read succeeds. A
GitHub rate limit (the `gh` text naming a primary or secondary limit, abuse detection, or HTTP
429) is a failed read like any other: it keeps the rows and blocks filing, and its reason stays in
the sync banner on the first answer without a retry. Because the operator's credential is shared
with every other process on the host and the limit clears itself, it never raises the
dashboard-wide error notification.

## Report, remove, or redesign a UI element

When the dashboard serves the harness source checkout with a Gitea address for harness-owned
reporting, every page carries three UI issue controls in the mode rail's application actions,
beside commands, notifications, and theme: `Report UI issue`, `Remove element`, and `Redesign
element`. A host project, or the harness checkout without `DEVBOARD_GITEA_URL`, renders none of
them and disables their palette commands, so no page offers a filing control that cannot work.
Each is a 28px icon control with an accessible name and `aria-pressed="true"` while its action is
armed; the outcome toast and its error stay out of element picking. `Esc` cancels a mode that is
not filing, and `app.report.cancel` cancels any active mode from the palette. While one request is
in flight every control is disabled and the active one is labelled `Filing the UI issue`, so one
click or one double-click files at most one issue.

`Report UI issue` enters element-selection mode: the element under the pointer is outlined, and a
click opens a report panel anchored beside it, without filing anything yet. The panel shows the
selected element's selector path; the report text is free-form. `File issue`, or `Enter` in the
composer (`Shift+Enter` inserts a newline), posts the report and the captured context to
`POST /reports`, the server records the report and files the issue through the configured Gitea
API as its own background work, and the panel closes back into report selection mode so another
element can be picked without leaving and re-entering the mode. A successful filing shows a
`Report filed.` toast with an `Open issue` link to the created issue, which appears when the
record settles even though the action answered at once. `Esc`, the control again, or `Cancel`
leaves the mode, a failed report stays in the panel with its error, and a click in selection mode
never activates the element. The toast survives leaving the mode: a success dismisses itself after
eight seconds, a failure stays until dismissed or replaced.

The panel also answers questions. `Ask` sends the typed question and the captured element
context — route, URL, selector, viewport, visible text, DOM excerpt, and capture time — over the
existing REST API to a background ACP agent started from `AGENT_COMMAND`. The agent runs in the
host repository root, and its answer streams into a compact transcript in the same panel as plain
text, with preserved line breaks and no Markdown interpretation. Every prompt tells it the
conversation is `read-only`: never edit files, run mutating commands, file issues, commit, or
push. It also tells it to answer in at most `three short sentences` and about 400 characters in
plain text. That is a prompt-level rule, not a sandbox. A turn that streams no text or activity
for 120 seconds ends with an error, and one turn stops at 15 minutes even while it keeps reporting
progress.

One conversation exists `per selected element`, and only while its panel is open. Escape, `×`,
`Cancel`, a new pick, a successful filing, or a lost connection closes it: the server kills the
agent and the transcript is discarded. Reopening a panel starts a new conversation, selecting a
different element never resumes the previous one, nothing is written to `localStorage` or the
state directory, and a page reload loses it. While a turn is pending the composer and both action
buttons are disabled, `Ask` reads `Asking…`, and `Cancel` stays enabled. A failed start, an exited
agent, a prompt the agent never answered inside its deadline, or a rejected prompt shows the error
in the panel, keeps the question and earlier answers, and accepts the next question: the failed
turn's question returns to the composer, so `File issue`, `Ask`, and `Goal` are enabled again and
one `Ask` click re-asks it. `Ask` never calls `POST /reports` and creates no issue.

Filing or proposing from a panel that has answered questions carries the visible Ask conversation
into the issue or draft as a `## Ask conversation` block between the request and
`## Captured UI context`, labelled `You:` and `Agent:` per turn. The conversation is bounded to 40
turns, 4000 characters per turn, and 12000 characters in total; when it exceeds that, the newest
whole turns are kept and the oldest dropped. Each turn's `role` is `DEVELOPER` or `AGENT`; any
other value is refused with HTTP 400. A panel without a conversation produces no block, and
a conversation is never resumed from storage.

`Goal` turns the composer text into a raw proposed goal instead of an issue. With non-whitespace
text it posts `report`, the Ask turns as `turns` when the panel has one, and the same captured
element context to `POST /goal-proposals`; the server writes one Markdown draft under
`<REPO_DIR>/.devboard/goal-proposals/` and answers `201` with the common hypertext control
object `{ "links": { "draft": { "href": "file:///…/.devboard/goal-proposals/<file>.md" } } }`,
carrying the draft's absolute URI, plus a `Location` header naming that same URI. An idempotent
replay answers the same `201` body and the same `Location`. The directory is deliberately separate
from the final goal specs in `.devboard/goals/`: a draft is unprocessed input, and this action
never writes a goal document, `GOAL.md`, or an ADR, never files an issue, and never runs `gh`.
The file name is derived from the report inside the request: the first non-empty line,
lowercased, with every run of non-alphanumeric characters replaced by `-`, leading and trailing `-`
removed, and at most six hyphen-separated words, falling back to `ui-goal`; an existing name earns
`-2`, `-3`, … through an exclusive create, so the first draft is never overwritten. The request
starts no peer and waits for no model turn, so the `Goal` click answers within the UI's one-second
budget even when `AGENT_COMMAND` is slow, failing, or unconfigured. The body opens with
`# Proposed goal: <first line, whitespace collapsed, at most 200 characters>`, then the operator's
text verbatim, the `## Ask conversation` block when the panel has one, and the
`## Captured UI context` block an issue report carries. It carries no notice line or other prose
the operator did not write. A successful click closes the panel,
stays in report selection mode with an empty composer, and shows the
`Goal proposed: <repository-relative path>` toast as plain text with no link; a failed write keeps
the panel open with the server's error and leaves no draft. The drafts are ignored by git.

Both `POST /reports` and `POST /goal-proposals` accept an `Idempotency-Key` header, and so does
every REST route. A keyed REST request runs through the same store under a `METHOD path` scope: the
first request claims the key, a concurrent retry waits for that claim instead of dispatching the
command again, and the stored answer — status, `Location`, and body — replays for 24 hours,
bounded at 1000 entries, so a retry after a dashboard restart answers the same status and body. A
goal proposal's result is retained under `<STATE_DIR>/idempotency/` for 24 hours, so a retry
answers the first draft instead of creating a second, while a failed proposal is never retained. A
report's key owns one record under `<STATE_DIR>/reports/` for 24 hours: a `FILING` or `FILED`
record replays, and a `FAILED` record is filed again under the same record. A key is 1–255
characters with no control characters; an empty, oversized, or control-character key is refused
with `400`.

Every request may carry an `X-Flow-ID` header so one call flow stays correlatable across the
dashboard, its journal, and the forge. The server reads it on every request, echoes the same value
on that request's response headers — forwards it on the
outbound Gitea issue request `POST /reports` makes, and records it as the scope of the
journal record a failed mutating request writes. A value is 1–200 printable ASCII
characters with no spaces or control characters;
surrounding whitespace is trimmed, and an empty, oversized, or non-printable value is refused with
`400` before any handler runs. A request without the header keeps today's behavior: no outbound
header, no echoed header, and an unchanged journal record.

`Remove element` and `Redesign element` are one-click shortcuts. Selecting one arms it and shows a
shortcut-specific hint; the next click on any element files the issue immediately, with no panel
and no text field. Filing does not use client-supplied report text. A successful filing shows a
`Removal issue filed.` or `Redesign issue filed.` toast with an `Open issue` link to the created
issue and keeps the mode armed, so the next element is one click away; a failure shows a
`Removal issue failed: <message>` or `Redesign issue failed: <message>` alert toast, creates no
issue, and keeps the mode armed with the controls re-enabled. A success toast dismisses itself
after eight seconds; a failure stays until dismissed or replaced. Either survives `Esc`, the
active control, or `app.report.cancel`, because leaving the mode is not a reason to hide whether
the issue was created. The active control, `Esc`, or `app.report.cancel` returns to idle.

Both shortcuts use a fixed title and body, so the implementation agent starts from the captured
context rather than operator prose. The title is `[ui] Remove element: <selector>` or
`[ui] Redesign element: <selector>`, with the selector's whitespace collapsed and the whole title
clamped to 200 characters; an empty selector leaves `[ui] Remove element`. A removal body starts
with `## Removal request` and the instruction `Remove the selected UI element from the
interface.`. A redesign body starts with `## Redesign request` and the instruction `Check the
selected UI element and redesign it because it does not look good. Use the project UI/UX skill
(devboard-ui-ux) and this repository's DESIGN.md and design/tokens.json as the normative design
system.` Both bodies end with the same `## Captured UI context` block: route, URL, selected
element, viewport, capture time, visible text, and DOM excerpt.

The report title is `[ui] ` plus the first line of the report, at most 200 characters; its body is
the verbatim report followed by the same captured context, so the ticket stays authoritative
without a model in the loop.

Every request carries an `action` of `REPORT`, `REMOVE`, or `REDESIGN`; an absent `action` means
`REPORT`, the only action that requires report text, and any other value — including a lower-case
spelling — is refused with HTTP 400 before the Gitea request. Both endpoints are strict about their
body: `POST /reports` accepts `action`, `report`, `turns`, `route`, `url`, `selector`,
`dom_excerpt`, `visible_text`, `viewport`, and `captured_at`, `POST /goal-proposals` accepts the
same set without `action`, and any other top-level key is refused with HTTP 400 naming the first
unknown key before any Gitea request or draft write. A present `captured_at` must be an RFC 3339
date-time with upper-case `T` and `Z` separators, such as `2026-11-03T10:32:14.584Z`, and is
refused with HTTP 400 naming `captured_at` otherwise; an absent value stays optional, and an
accepted value is stored unchanged, so the filed issue or draft carries its upper-case `T` and `Z`.
Harness-owned reporting uses only the Gitea API and only in the harness source checkout:
`DEVBOARD_GITEA_URL` names the instance,
`GITEA_TOKEN` (or `DEVBOARD_GITEA_TOKEN`) authenticates it, and `DEVBOARD_RELEASE_REPO` selects
the repository (default `dsdenes/devboard`), so a report never lands in the host project's own
tracker and no `github.com` repository is used for filing. A host project's dashboard answers
`POST /reports` with HTTP 503 naming the project kind and performs no request, because reports are
the harness checkout's own capability. Starting the dashboard from the canonical
`.devboard` checkout resolves the HTTP origin itself when the `origin` remote is a Gitea SSH address
on this machine and neither variable is set: it probes the local listening ports for
`GET /api/v1/version` and uses the lowest matching loopback port. An explicit variable always wins,
an HTTP(S) origin needs no discovery, and an installed host never probes. Without a configured or
discovered origin the endpoint answers HTTP 503 naming `DEVBOARD_GITEA_URL` and performs no
request. A refused or failing request is reported in the filing toast and creates nothing. The
endpoint accepts only same-origin `POST` requests, bounds the body to 64 KB, and gives the request
60 seconds. A request whose method is not `POST` answers `405` with `Allow: POST` before the
disabled-reporting `503`, which therefore answers a `POST` only.

Every 4xx and 5xx response these routes answer is `application/problem+json` carrying `type`,
`title`, `status`, and `detail`, so a client reads one media type and one body shape. An accepted
`POST /reports` answers `202` with the report record: `id`, `title`, `status` (`FILING`, `FILED`,
or `FAILED`), `delivery_timeout_ms`, the `links.report.href` control naming the record, a
`Location` header naming that same URL, and, once the forge created the issue,
`links.issue.href` with the issue's absolute URL. `GET /reports/{id}` serves the same record and
answers `404` for an id this dashboard never issued. A keyed replay answers the record's current
state: `200` once it is `FILED`, `202` while it is `FILING`. No top-level `url` property remains.

`POST /reports`, `POST /goal-proposals`, `/agent-runs/{id}/output`, `/ready`, and the goal-draft
documents require no credential. The dashboard requires no credential on any bind address or Host
name, sends no cookie, and answers no `401` from its own gate. A listener exposed to a network is
guarded only by `DEVBOARD_ALLOWED_HOSTS` and the same-origin checks: a Host outside the allowlist
is refused, and a browser request whose Origin does not match the request's own origin is refused.
Provider API keys and forge credentials are unrelated to this surface.

An unexpected exception in either mutating endpoint answers `500` with the fixed Problem JSON
detail "An internal error occurred.": `POST /reports` and
`POST /goal-proposals` share that one fixed detail, record the exception text as a
`server-error` journal record prefixed with the endpoint, and never return the text to the
client.

A failed Gitea delivery answers `502` with the fixed Problem JSON detail "The issue could not be
filed.", and a delivery that runs past its bound answers `504` with the timeout detail. A
connection that never opened is retried on the shared 1, 2, 4, and 8 second transient schedule
before the delivery fails, because the forge never saw that request and a retry cannot file a
second issue; every attempt and every pause stays inside the same bound. The upstream error text,
which names the Gitea request path, carries the socket answer beneath it — `Connection refused` or
`operation timed out` — and the first line of an upstream response, reaches only the journal,
prefixed with the endpoint, so no stack trace or other implementation internal is ever returned. A
forge that answered nothing at all is a transient delivery delay: it is recorded as an `activity`
record naming the delay and never as a `server-error`. A forge that answered its own transient
refusal — a rate limit, or a server-side failure such as its own busy database — settles the report
as failed and is recorded as an `activity` record naming the failure and never as a `server-error`;
the request is not retried, because the forge may have applied it before failing. An answer this
server could not use — a creation the forge refused outright, other than a rejected credential, or
a document missing its issue — is this server's own fault and is recorded as a `server-error`. A
refused payload keeps its own `400` detail.

## Container

Build the container from the `.devboard` context at the repository root:

```bash
docker build -t devboard-adr-ui .devboard
docker run --rm -d --name devboard-adr-ui -p 127.0.0.1:8080:8080 \
  -v "$PWD:/repo" \
  -v "$(command -v omp):/usr/local/bin/omp:ro" \
  devboard-adr-ui
```

The image ships `git` for every git-backed action it spawns by name and `ca-certificates` for TLS.
The agent CLI is the operator's mount: the run above places the host's `omp` on the image's `PATH`,
where the default `AGENT_COMMAND` (`omp acp`) resolves, and `-e AGENT_COMMAND=<command>` selects a
different program. `serve` refuses to start, naming the program, when it cannot resolve an
executable it could spawn, so a container never serves pages whose every Start and git-backed
action would fail on a missing executable. The container runs as root while the mounted repository
belongs to the invoking user, so the image's system git config trusts the mount; every
git-backed action reads it as the same repository without a "dubious ownership" refusal.

The container reads `/repo/adrs` and listens on port `8080`. The repository mount is writable because agent runs write their worktrees, goal documents, and Codebase artifacts into `/repo`; the dashboard itself writes no document by hand. Docker publishes the port on the host's loopback interface only. The container process binds `0.0.0.0` because Docker forwards published traffic to the container interface; the local-only access boundary is enforced by the `127.0.0.1` host publish.

## REST transport

The browser and the dashboard exchange every read, every action, and every workspace update over
a resource-oriented HTTP API served at the root. `.devboard/openapi.yaml` is the authoritative
OpenAPI 3.1 document; `contract/command-map.json` maps every one of the 82 retired command names
to the `METHOD /path` that replaced it.

- A GET answers its representation as `{"frames": [...]}`. The client's one scheduler reads each
  resource at the cadence its claiming surface earns (the cadence table above), issues at most one
  in-flight request per resource, pauses while the document is hidden, and resumes on
  `visibilitychange`.
- Every resource GET supports `ETag` and answers `304` with no body for a matching
  `If-None-Match`, negotiates gzip through `Accept-Encoding`, and answers `HEAD` with the same
  headers and no body. A wrong method answers `405` with `Allow`.
- A creation answers `201` with `Location` and honors `Idempotency-Key`. Every 4xx and 5xx is
  `application/problem+json` carrying `type`, `title`, `status`, and `detail`.
- A collection that can exceed 200 entries (`GET /records`) accepts `cursor` and `limit` and
  answers a page object with `self`, `next`, and `prev`.
- `POST /reports` records the report, answers `202` with its `Location` and `links.report.href`,
  files the issue as its own background work, and serves the record at `GET /reports/{id}`; it
  keeps the submission fields, the `Idempotency-Key` behavior, and the `503` without
  `DEVBOARD_GITEA_URL`. `/feedback` answers `404 Problem JSON`.
- `POST /goal-proposals` and `/ready` keep their request, response, and header contracts.
- The API is loopback-only and presents no credential. A Host this listener does not serve
  answers `421` (or `403` on the mutating reporting endpoints), and a cross-origin request
  answers `403`; both are Problem JSON on every route.
- A 404 Problem on any path in `openapi.yaml` is the documented stale-bundle refusal: a page
  built against an older revision reloads once. A second refusal is reported and starts no
  reload loop.
- A path under a root the REST surface owns, or under `flows`, `agent-runs`, `goal-proposals`,
  `ready`, or `reports`, that matches no route answers `404` Problem JSON naming the request —
  `This server serves no GET /issues/runs/.` — never the static file refusal, so a page that
  sends a path this server does not serve reads which request was refused. Any other missing
  path answers `The requested file was not found.`

### Per-run output sockets

The dashboard's only WebSocket belongs to one live ACP run:

- `GET /agent-runs` lists the runs the dashboard can see. Every run representation carries an
  absolute hypermedia `output` link naming that run (`ws://<host>/agent-runs/<id>/output`).
- `GET /agent-runs/{id}` reports the same lifecycle the run's socket reports, at the next poll.
- A socket replays the run's retained journal from a cursor and then follows it live. Without a
  cursor it replays every retained entry in order; with `after=<cursor>` it replays exactly the
  entries after that cursor; a cursor older than the retained window yields one `reset` marker
  naming the retained window start and then the retained entries. An `activity.json` that was
  trimmed, rewritten, or shortened yields that same marker once, followed by the whole retained
  log, so the lines after it replace the copy a subscriber holds instead of appending to it.
  Reconnecting with the last cursor delivers no duplicate and no gap.
- Every frame carries the run's `run` identity, and every output entry carries a monotonically
  increasing `cursor`. The only frame kinds are that run's `state`, `question`, `activity`,
  assistant `text`, `stderr`, terminal `status`, and the `reset` marker above. No frame carries
  version, replacement, project, providers, resources, skills, records, issues, drafts, flow or
  discover workspace state, goal state, another agent's state, or another run's output. A stopped
  run holds no open socket.
- One sample serves every viewer. A run's state is sampled once per 500 ms and its activity
  journals are checked once per 250 ms, however many sockets are open; the sample fans out to
  each socket's own cursor. Every state file is read through one `(mtime, len)` cache, so an
  unchanged file is never re-read and a viewer with several runs open costs one `stat` per file
  per interval. A socket's first tick samples its run, so a new subscriber starts current.
- `GET /agent-runs` carries an `ETag`; a request whose `If-None-Match` names it answers `304`
  with an empty body and reads no run record, and only a record whose file changed is read
  again.
- A run record still says `running` after its worker died. The recorded worker pid and the kernel
  start tick recorded beside it are the authority: a record is live only while a process holds
  that pid with that start tick, so a recycled pid never revives it. A record whose pid is gone or
  whose start tick is absent or different is represented with a stopped lifecycle, is not in the
  live set a viewer opens sockets for, and its bytes are never rewritten. A socket another viewer
  already holds samples the record on the tick that finds the worker gone, pushes the one terminal
  `status` frame naming that stopped lifecycle, and only then closes; the `state` frame on the
  same sample names the same word, so the two frames never disagree.
- The MCP server, the desktop launcher, and `devboard bench` use the same REST API. The launcher
  restarts a dashboard with one `POST /server-restarts`; `devboard bench` measures a REST read
  and names the method and path, and `devboard bench cpu --scenario runs-view --json` (or
  `--scenario all-workers`) builds a scratch host under `.test-tmp`, measures the scenario's
  processes, and prints the dashboard's and the workers' `cpuPercent` and
  `readBytesPerSecond`.

## Tests

```bash
cd .devboard
cargo fmt --check --all
cargo clippy --workspace --all-targets -- -D warnings
bun run test                             # the Rust workspace runner, one binary per core
cargo test -p devboard-contract          # the whole HTTP contract corpus
bun install --frozen-lockfile
bun run build
bun run check
bun run test:client                      # the client suite, one file per core
# The operator suite: one serial browser session against the built dashboard,
# a throwaway fixture repository, and the live Gitea.
set -a; . ../.env; set +a
bunx playwright test --config e2e/playwright.config.ts
```

The browser suite under `e2e/` is an operator tool and a one-time proof, not a CI gate: no
workflow and no release suite runs it. It starts the built `devboard serve` binary serving the
built client bundle against a fixture repository under `.test-tmp/`, points at the live Gitea,
and answers every agent prompt with `devboard acp-stub`. It proves, through the real controls,
that each background family and the Issues worker start and stop without a surviving process,
that a report filed through the overlay becomes a linked issue, and that five start/stop cycles
leave the dashboard ready and the board unchanged. Its report and traces stay under `.tmp/e2e/`.

The rest of the surfaces below run from the current tree; the two suite entry points need Bun on
`PATH`, while the harness binary itself needs neither Node nor Bun:

- **Rust workspace tests** cover the dashboard, every worker family, the MCP server, install and
  update, the release train, and the CLI; `bun run test` builds them and runs one test binary per
  available core.
- **Contract corpus tests** replay every recorded HTTP case against the Rust dashboard.
- **Client unit tests** (`bun run test:client`) cover the Svelte client at one file per available
  core, and `bun run build` plus `bun run check` cover its bundle and typecheck.
- **CLI and HTTP smoke checks** exercise `devboard install`, `devboard update`, `devboard doctor`,
  `devboard cleanup`, `devboard worker`, `devboard publish`, and the readiness endpoint against
  throwaway hosts under `.devboard/.test-tmp/`.
- **The container gate** builds the image from `.devboard` and proves `GET /ready` without one.

Every fixture stays under `.devboard/.tmp` or `.devboard/.test-tmp`; no Rust or client test uses
the network or a real model, and the browser suite is the one surface that talks to the live
Gitea, by design.

## Code comments and documentation

This is a hard rule, not a style preference. It admits no exception for clarity, helpfulness, or
convenience.

- Never add a code comment: no docstring, block comment, line comment, annotation, doc attribute,
  or explanatory note in source, tests, configuration, or scripts. Names and structure carry the
  meaning.
- Never edit, reword, move, or delete an existing comment. A comment attached to code this change
  deletes goes with that code; every other comment stays byte-for-byte.
- Never create or update a documentation file: no Markdown, README, CHANGELOG, `docs/` page,
  design note, release note, summary, or usage guide.
- A file this skill names as its required artifact — a goal text, decision record, glossary, sheet,
  skill, result document, draft, or request — is that artifact, not documentation: write exactly
  it, and never describe in it how the work was done.
- When the change leaves an existing comment or document false, leave it untouched and name the
  drift in the result. Never correct it.
