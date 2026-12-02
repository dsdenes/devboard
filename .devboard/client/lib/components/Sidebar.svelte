<script lang="ts">
  import Button from "./ui/button.svelte";
  import SaveFeedback from "./SaveFeedback.svelte";
  import ExternalLink from "lucide-svelte/icons/external-link";
  import { DISCOVER_AGENTS } from "../../../lib/discover-agents.ts";
  import { SECTION_TABS, SKILL_TABS } from "../discover-format";
  import {
    agentLifecycleRunState,
    discoverAgentRunState,
    discoverRunSummary,
    discoverSuiteRunState,
    flowRunState,
    issuesRunState,
    runStateTone,
    type DiscoverRunSummary,
    type RunState,
  } from "../run-state";
  import { DEVBOARD_SIDEBAR } from "../devboard.svelte";
  import { discover } from "../discover.svelte";
  import { flow } from "../flow.svelte";
  import { goal, goalSkills } from "../goal.svelte";
  import { isHttpUrl } from "../flow-presentation";
  import { laneLabel } from "../goal-presentation";
  import { goalDrafts } from "../goal-drafts.svelte";
  import { issues } from "../issues.svelte";
  import { queueCounts, queueSummary } from "../issues-queue";
  import { agents } from "../agents.svelte";
  import { DELIVERY_FEEDBACK_SCOPE, DELIVERY_MODE_LABELS, delivery } from "../delivery.svelte";
  import { statusTone, verificationTone } from "../status-tone";
  import { layout } from "../layout.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import type { DiscoverSkillState, DiscoverTab, Lane, Mode } from "../types";

  interface Props {
    openTab: (mode: Mode, tab: WorkspaceTab) => void;
    focusLater?: (mode: Mode, selector: string) => Promise<void>;
  }

  let { openTab, focusLater }: Props = $props();

  const active = $derived(layout.activeTab[layout.mode]);
  /**
   * The lane list's single Tab stop: the open lane, or the first lane while no
   * lane is open, so a keyboard operator reaches the list in one key press.
   */
  const laneTabStop = $derived(
    active !== null && active.startsWith("lane:")
      ? active
      : goal.lanes[0] === undefined
        ? null
        : `lane:${goal.lanes[0].id}`,
  );
  const issueQueue = $derived(queueCounts(issues.queue));
  const modeLabel = $derived(
    layout.mode === "goal"
      ? "Goal"
      : layout.mode === "issues"
        ? "Issues"
        : layout.mode === "flow"
          ? "Flow"
          : layout.mode === "discover"
            ? "Discover"
            : "Devboard",
  );
  const resolvedCount = $derived(goal.records.filter((record) => !record.pending).length);
  const pendingRecords = $derived(goal.records.filter((record) => record.pending));
  const progressPercent = $derived(
    goal.records.length === 0 ? 0 : Math.round((resolvedCount / goal.records.length) * 100),
  );
  const stageWord = $derived(
    goal.lifecycle.paused
      ? "paused"
      : goal.lifecycle.stage === "goal"
        ? "idle"
        : goal.lifecycle.stage === "epic"
          ? "epics"
          : goal.lifecycle.stage === "adr"
            ? "ADRs"
            : goal.lifecycle.stage === "implementation"
              ? "implementation"
              : "finished",
  );
  const termCount = $derived(
    discover.contexts.reduce(
      (total, context) =>
        total + context.concepts.filter((concept) => concept.status !== "invalidated").length,
      0,
    ),
  );
  /**
   * The Glossary entry's trailing meta: the published term count, omitted while
   * its run is live and has published nothing yet, because a zero there is the
   * crawl's starting point rather than a fact about the project.
   */
  function showTermCount(runState: RunState): boolean {
    if (termCount > 0) return true;
    return runState !== "running" && runState !== "answer";
  }

  function skillState(name: string): DiscoverSkillState {
    return discover.skillState(name);
  }

  /** One Discover agent's own entry state; never another agent's or the suite's. */
  function agentRun(id: string): RunState {
    return discoverAgentRunState(
      discover.agent(id)?.state ?? null,
      discover.agentQuestionOf(id) !== null,
    );
  }

  /**
   * The agent page a Discover section or skill entry belongs to: the Overview
   * reports the suite and names no single agent, and every other entry reads
   * the agent that publishes its document or skill.
   */
  function tabAgentId(tab: DiscoverTab): string | null {
    if (tab.id === "overview") return null;
    if (tab.id === "glossary") return "discover-glossary";
    if (tab.id === "pr-style") return "discover-pr-style";
    if (tab.id === "pr-comment-knowledge") return "discover-pr-knowledge";
    return DISCOVER_AGENTS.find((agent) => agent.skill === tab.skill)?.id ?? null;
  }

  /** One Discover agent's last-run line, question included. */
  function agentLastRun(id: string): DiscoverRunSummary {
    return discoverRunSummary(
      discover.agent(id),
      discover.agentQuestionOf(id) !== null,
    );
  }

  /** The last-run line one section or skill entry shows, or null for the suite. */
  function tabLastRun(tab: DiscoverTab): DiscoverRunSummary | null {
    const id = tabAgentId(tab);
    return id === null ? null : agentLastRun(id);
  }

  /**
   * A Discover section or skill entry reads only the source its page belongs
   * to: the Overview reads the eight-agent suite, the section entries read
   * their own agent, and every skill entry reads the agent that owns it.
   */
  function tabRun(tab: DiscoverTab): RunState {
    if (tab.id === "overview") {
      return discoverSuiteRunState(
        discover.runningAll,
        discover.allFailed !== null,
        discover.question !== null,
      );
    }
    const owner = tabAgentId(tab);
    return owner === null ? "idle" : agentRun(owner);
  }

  /**
   * The Goal implementation entry: a manual run or the lifecycle's live step.
   * A waiting question wins over idle and running, because a paused lane keeps
   * its question and the run cannot advance until it is answered.
   */
  function implementationRun(): RunState {
    if (goal.questionWaiting) return "answer";
    if (goal.running || (goal.lifecycleActive && !goal.lifecycle.paused)) return "running";
    return "idle";
  }

  /** The Issues overview entry reads the family's one shared state derivation. */
  function issuesOverviewRun(): RunState {
    return issuesRunState(
      issues.lifecycle,
      issues.agents.some((agent) => agent.question !== null),
    );
  }

  /** The Draft goals entry: any live elaboration, a waiting question, its last failure. */
  function draftsRun(): RunState {
    const runs = Object.values(goalDrafts.draftRuns);
    if (runs.some((run) => run.question !== null)) return "answer";
    if (runs.some((run) => run.status === "running")) return "running";
    const finished = runs
      .filter((run) => run.finishedAt !== null)
      .sort(
        (left, right) =>
          (Date.parse(right.finishedAt ?? "") || 0) - (Date.parse(left.finishedAt ?? "") || 0),
      );
    return finished[0]?.status === "failed" ? "failed" : "idle";
  }

  /** The Flow overview and Session status entries read only the Flow session. */
  function flowRun(): RunState {
    return flowRunState(flow.status, flow.question !== null);
  }

  /** One background-agent entry reads only its own lifecycle. */
  function agentRunState(id: string): RunState {
    return agentLifecycleRunState(agents.lifecycle(id), agents.question(id) !== null);
  }

  function isActive(id: string): boolean {
    return active === id;
  }

  function open(mode: Mode, id: string, kind: string, resourceId: string, title: string): void {
    openTab(mode, { id, kind, resourceId, title });
  }

  /** Opens a lane and keeps focus on its tab, so focus and selection move together. */
  function focusLane(lane: Lane): void {
    open("goal", `lane:${lane.id}`, "lane", lane.id, laneLabel(lane));
    document.getElementById(`lane-tab-${lane.id}`)?.focus();
  }

  /**
   * The lane list declares the tabs pattern, so it owns that pattern's inputs:
   * the arrows, Home, and End move focus and the open lane together, and each
   * handled key stops the page from scrolling with it.
   */
  function handleLanesKeydown(event: KeyboardEvent): void {
    const lanes = goal.lanes;
    if (lanes.length === 0) return;
    const focusedTab =
      event.target instanceof HTMLElement ? event.target.closest('[role="tab"]') : null;
    const focusedId = focusedTab?.getAttribute("data-lane") ?? null;
    const focused = lanes.findIndex((lane) => lane.id === focusedId);
    const selected = lanes.findIndex((lane) => isActive(`lane:${lane.id}`));
    const index = focused !== -1 ? focused : selected !== -1 ? selected : 0;
    const last = lanes.length - 1;
    const next =
      event.key === "ArrowDown" || event.key === "ArrowRight"
        ? index === last
          ? 0
          : index + 1
        : event.key === "ArrowUp" || event.key === "ArrowLeft"
          ? index === 0
            ? last
            : index - 1
          : event.key === "Home"
            ? 0
            : event.key === "End"
              ? last
              : null;
    if (next === null) return;
    const nextLane = lanes[next];
    if (nextLane === undefined) return;
    event.preventDefault();
    focusLane(nextLane);
  }
</script>

{#snippet entryLabel(label: string, last: DiscoverRunSummary | null)}
  <span class="sidebar-item__text">
    <span class="sidebar-item__label">{label}</span>
    {#if last !== null}
      <span
        class="sidebar-item__last-run"
        data-result={last.outcome}
        data-testid="discover-last-run"
        title={last.title}
      >
        {last.text}
      </span>
    {/if}
  </span>
{/snippet}

<aside class="sidebar" data-testid="sidebar" aria-label={`${modeLabel} sidebar`}>
  <div class="sidebar__body">
    {#if layout.mode === "goal"}
      <section class="sidebar-group" aria-label="Plan">
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("overview")}
          data-command="open.goal.overview"
          data-testid="open-implementation"
          data-run-state={implementationRun()}
          onclick={() => open("goal", "overview", "overview", "overview", "Implementation")}
        >
          <span class="sidebar-item__label">Implementation</span>
          <span class="sidebar-item__meta">{goal.lifecycleActive ? stageWord : goal.running ? "manual" : "idle"}</span>
          {#if implementationRun() !== "idle"}
            <span
              class="badge"
              data-tone={runStateTone(implementationRun())}
              data-testid="run-state-badge"
            >
              {implementationRun()}
            </span>
          {/if}
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("goal-document")}
          data-command="goal.document.open"
          onclick={() =>
            open("goal", "goal-document", "goal-document", "goal-document", "Goal document")}
        >
          <span class="sidebar-item__label">Goal document</span>
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("adrs")}
          data-command="goal.adrs.open"
          data-testid="open-adrs"
          onclick={() => open("goal", "adrs", "adrs", "adrs", "ADRs")}
        >
          <span class="sidebar-item__label">ADRs</span>
          <span class="sidebar-item__meta">{goal.pendingCount} pending</span>
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("skills")}
          data-command="goal.skills.open"
          data-testid="goal-skills-open"
          data-run-state={goalSkills.skillsPrepActive ? "running" : "idle"}
          onclick={() => open("goal", "skills", "skills", "skills", "Skills")}
        >
          <span class="sidebar-item__label">Skills</span>
          <span class="sidebar-item__meta">{goalSkills.preparedSkills.length}</span>
          {#if goalSkills.skillsPrepActive}
            <span class="badge" data-tone={runStateTone("running")} data-testid="run-state-badge">
              running
            </span>
          {/if}
        </Button>
      </section>

      {#if goal.pendingCount > 0}
      <section class="sidebar-group" aria-label="ADR records" data-testid="sidebar-records">
        <div class="sidebar-group__title">
          <span>ADR records</span>
          <span>{resolvedCount}/{goal.records.length}</span>
        </div>
        <div
          class="sidebar-progress"
          role="progressbar"
          aria-label="Resolved decision records"
          aria-valuemin="0"
          aria-valuemax={goal.records.length}
          aria-valuenow={resolvedCount}
        >
          <span style={`width: ${progressPercent}%`}></span>
        </div>
        {#if goal.records.length === 0}
          <p class="sidebar-empty">No records yet.</p>
        {:else}
          {#each pendingRecords as entry (entry.file)}
            <Button
              bare
              class="sidebar-item"
              aria-current={isActive(`adr:${entry.file}`)}
              data-command={`goal.adr.open.${entry.file}`}
              data-testid="sidebar-adr"
              data-file={entry.file}
              data-pending="true"
              title={`${entry.title} — ${entry.status || "Unknown"}`}
              onclick={() => open("goal", `adr:${entry.file}`, "adr", entry.file, entry.title)}
            >
              <span class="sidebar-item__label">{entry.title}</span>
              {#if goal.next === entry.file}
                <span class="badge" data-tone="accent">Next</span>
              {:else}
                <span class="sidebar-item__meta">{entry.status || "Unknown"}</span>
              {/if}
            </Button>
          {/each}
          <Button
            bare
            class="sidebar-item"
            data-command="goal.adrs.open"
            data-testid="sidebar-all-records"
            onclick={() => open("goal", "adrs", "adrs", "adrs", "ADRs")}
          >
            <span class="sidebar-item__label">All records</span>
            <span class="sidebar-item__meta">{goal.records.length}</span>
          </Button>
        {/if}
      </section>
      {/if}

      <section class="sidebar-group" aria-label="Lanes" data-testid="lane-tabs">
        <div class="sidebar-group__title">
          <span>Lanes</span>
          {#if goal.lanes.length > 0}
            <span>{goal.runningLanes} running · {goal.lanes.length}</span>
          {/if}
        </div>
        <!-- The lane tabs carry the roving tabindex, so the tablist itself is not a focus target. -->
        <!-- svelte-ignore a11y_interactive_supports_focus -->
        <div
          role="tablist"
          aria-label="Agent lanes"
          aria-orientation="vertical"
          onkeydown={handleLanesKeydown}
        >
          {#each goal.lanes as lane (lane.id)}
            {@const label = laneLabel(lane)}
            <Button
              bare
              class="sidebar-item"
              role="tab"
              id={`lane-tab-${lane.id}`}
              aria-controls="lane-panel"
              aria-selected={isActive(`lane:${lane.id}`)}
              tabindex={laneTabStop === `lane:${lane.id}` ? 0 : -1}
              aria-label={`${label} (${lane.status})`}
              data-testid="lane-tab"
              data-lane={lane.id}
              data-kind={lane.kind}
              data-epic={lane.epic === null ? undefined : String(lane.epic.number)}
              data-record={lane.record?.file}
              data-attempt={lane.attempt}
              data-status={lane.status}
              data-command={`goal.lane.open.${lane.id}`}
              onclick={() => open("goal", `lane:${lane.id}`, "lane", lane.id, label)}
            >
              <span class="sidebar-item__label">{label}</span>
              <span class="badge" data-tone={statusTone(lane.status)}>
                {lane.status}
              </span>
            </Button>
          {/each}
        </div>
        {#if goal.lanes.length === 0}
          <p class="sidebar-empty">No lanes yet.</p>
        {/if}
      </section>

    {:else if layout.mode === "issues"}
      <section class="sidebar-group" aria-label="Issues surfaces">
        <div class="sidebar-group__title">Issues surfaces</div>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("overview")}
          data-command="open.issues.overview"
          data-testid="open-issues-overview"
          data-run-state={issuesOverviewRun()}
          onclick={() => open("issues", "overview", "overview", "overview", "Overview")}
        >
          <span class="sidebar-item__label">Overview</span>
          <span class="badge" data-tone={statusTone(issues.lifecycle)}>
            {issues.lifecycle}
          </span>
          {#if issuesOverviewRun() === "answer"}
            <span class="badge" data-tone={runStateTone("answer")} data-testid="run-state-badge">
              answer
            </span>
          {/if}
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("issues")}
          data-command="open.issues.issues"
          data-testid="open-issues-queue"
          onclick={() => open("issues", "issues", "queue", "issues", "Issues")}
        >
          <span class="sidebar-item__label">Issues</span>
          <span class="sidebar-item__meta">{queueSummary(issueQueue)}</span>
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("drafts")}
          aria-label="Draft goals, Issues mode, Alt+2"
          data-command="open.issues.drafts"
          data-testid="open-issues-drafts"
          data-run-state={draftsRun()}
          onclick={() => open("issues", "drafts", "drafts", "drafts", "Draft goals")}
        >
          <span class="sidebar-item__label">Draft goals</span>
          <span class="sidebar-item__meta">{goalDrafts.drafts.length}</span>
          {#if draftsRun() !== "idle"}
            <span class="badge" data-tone={runStateTone(draftsRun())} data-testid="run-state-badge">
              {draftsRun()}
            </span>
          {/if}
        </Button>
      </section>
    {:else if layout.mode === "flow"}
      <section class="sidebar-group" aria-label="Flow surfaces">
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("overview")}
          data-command="open.flow.overview"
          data-run-state={flowRun()}
          onclick={() => open("flow", "overview", "overview", "overview", "Overview")}
        >
          <span class="sidebar-item__label">Overview</span>
          {#if flow.status !== "none"}
            <span class="badge" data-tone={statusTone(flow.status)}>
              {flow.status}
            </span>
          {/if}
          {#if flowRun() === "answer"}
            <span class="badge" data-tone={runStateTone("answer")} data-testid="run-state-badge">
              answer
            </span>
          {/if}
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("decisions")}
          data-command="open.flow.decisions"
          onclick={() => open("flow", "decisions", "decisions", "decisions", "Decision board")}
        >
          <span class="sidebar-item__label">Decision board</span>
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("steering")}
          data-command="open.flow.steering"
          onclick={() => open("flow", "steering", "steering", "steering", "Steering")}
        >
          <span class="sidebar-item__label">Steering</span>
          <span class="sidebar-item__meta">{flow.steering.length}</span>
        </Button>
        <Button
          bare
          class="sidebar-item"
          aria-current={isActive("history")}
          data-command="open.flow.history"
          onclick={() => open("flow", "history", "history", "history", "History")}
        >
          <span class="sidebar-item__label">History</span>
          <span class="sidebar-item__meta">{flow.history.length}</span>
        </Button>
      </section>

      <section class="sidebar-group" aria-label="Session">
        <div class="sidebar-group__title">Session</div>
        <Button
          bare
          class="sidebar-item"
          data-command="open.flow.overview"
          data-run-state={flowRun()}
          onclick={() => open("flow", "overview", "overview", "overview", "Overview")}
        >
          <span class="sidebar-item__label">Status</span>
          {#if flow.status !== "none"}
            <span class="badge" data-tone={statusTone(flow.status)}>
              {flow.status}
            </span>
          {/if}
          {#if flowRun() === "answer"}
            <span class="badge" data-tone={runStateTone("answer")} data-testid="run-state-badge">
              answer
            </span>
          {/if}
        </Button>
        {#if flow.branch !== null}
          <div class="sidebar-item__meta" style="padding: 0 6px 4px;">branch {flow.branch}</div>
        {/if}
        {#if flow.pr !== null}
          {@const prLabel = `Open pull request #${flow.pr.number} on ${flow.pr.forge}`}
          <div class="sidebar-item sidebar-item--row" data-testid="flow-pr-row">
            <Button
              bare
              class="sidebar-item__action"
              data-command="open.flow.overview"
              title={flow.pr.url}
              onclick={() => open("flow", "overview", "overview", "overview", "Overview")}
            >
              <span class="sidebar-item__label">Pull request</span>
              <span class="badge" data-tone={flow.pr.state === "merged" ? "success" : "accent"}>
                #{flow.pr.number} {flow.pr.state}
              </span>
            </Button>
            {#if isHttpUrl(flow.pr.url)}
              <a
                class="sidebar-item__external"
                href={flow.pr.url}
                target="_blank"
                rel="noopener noreferrer"
                aria-label={prLabel}
                title={prLabel}
                data-testid="open-flow-pr"
              >
                <ExternalLink size={12} aria-hidden="true" />
              </a>
            {/if}
          </div>
        {:else}
          <div class="sidebar-item__meta" style="padding: 0 6px 4px;">no pull request</div>
        {/if}
      </section>

      <section class="sidebar-group" aria-label="Change widgets">
        <div class="sidebar-group__title">
          <span>Widgets</span>
          <span>{flow.widgets.length}</span>
        </div>
        {#each flow.widgets as widget (widget.id)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(`widget:${widget.id}`)}
            data-command={`flow.widget.open.${widget.id}`}
            data-widget-id={widget.id}
            data-category={widget.category}
            data-accepted={widget.accepted ? "true" : "false"}
            title={`${widget.category} · ${widget.summary}`}
            onclick={() =>
              open("flow", `widget:${widget.id}`, "widget", widget.id, widget.concept)}
          >
            <span class="sidebar-item__label">{widget.concept}</span>
            <span class="badge" data-tone={widget.accepted ? "success" : "warning"}>
              {widget.accepted ? "accepted" : "open"}
            </span>
          </Button>
        {:else}
          <p class="sidebar-empty">No widgets yet.</p>
        {/each}
      </section>

      <section class="sidebar-group" aria-label="Changed files">
        <div class="sidebar-group__title">
          <span>Changed files</span>
          <span>{flow.files.length}</span>
        </div>
        {#each flow.files as file (file.path)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(`file:${file.path}`)}
            data-command={`flow.file.open.${file.path}`}
            title={file.path}
            onclick={() =>
              open("flow", `file:${file.path}`, "file", file.path, file.path.split("/").pop() ?? file.path)}
          >
            <span class="sidebar-item__label mono">{file.path}</span>
            <span class="badge" data-tone={file.status === "deleted" ? "error" : "accent"}>
              {file.status}
            </span>
          </Button>
        {:else}
          <p class="sidebar-empty">No changed files.</p>
        {/each}
      </section>

      <section class="sidebar-group" aria-label="Checkpoints">
        <div class="sidebar-group__title">
          <span>Checkpoints</span>
          <span>{flow.checkpoints.length}</span>
        </div>
        {#each flow.checkpoints as checkpoint (checkpoint.id)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(`checkpoint:${checkpoint.id}`)}
            data-command={`flow.checkpoint.open.${checkpoint.id}`}
            title={checkpoint.summary}
            onclick={() =>
              open(
                "flow",
                `checkpoint:${checkpoint.id}`,
                "checkpoint",
                checkpoint.id,
                checkpoint.summary,
              )}
          >
            <span class="sidebar-item__label">{checkpoint.summary}</span>
            <span class="badge" data-tone={verificationTone(checkpoint.verification)}>
              {checkpoint.verification}
            </span>
          </Button>
        {:else}
          <p class="sidebar-empty">No checkpoints.</p>
        {/each}
      </section>

      <section class="sidebar-group" aria-label="Blockers">
        <div class="sidebar-group__title">
          <span>Blockers</span>
          <span>{flow.blockers.filter((blocker) => !blocker.dismissed).length} open</span>
        </div>
        {#each flow.blockers as blocker (blocker.id)}
          <Button
            bare
            class="sidebar-item"
            data-command={`flow.blocker.open.${blocker.id}`}
            data-dismissed={blocker.dismissed ? "true" : "false"}
            title={blocker.text}
            onclick={() => {
              open("flow", "overview", "overview", "overview", "Overview");
              void focusLater?.("flow", `#flow-blocker-${blocker.id}`);
            }}
          >
            <span class="sidebar-item__label">{blocker.text}</span>
            <span class="badge" data-tone={blocker.dismissed ? "success" : "error"}>
              {blocker.dismissed ? "dismissed" : "open"}
            </span>
          </Button>
        {:else}
          <p class="sidebar-empty">No blockers.</p>
        {/each}
      </section>
    {:else if layout.mode === "discover"}
      <section class="sidebar-group" aria-label="Discover sections">
        {#each SECTION_TABS as tab (tab.id)}
          {@const runState = tabRun(tab)}
          {@const lastRun = tabLastRun(tab)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(tab.id)}
            data-testid="discover-tab"
            data-tab={tab.id}
            data-run-state={runState}
            data-command={`discover.tab.${tab.id}`}
            onclick={() => open("discover", tab.id, tab.id, tab.id, tab.label)}
          >
            {@render entryLabel(tab.label, lastRun)}
            {#if tab.id === "overview" && runState !== "idle"}
              <span
                class="badge"
                data-tone={runStateTone(runState)}
                data-testid="discover-running"
              >
                {runState}
              </span>
            {/if}
            {#if tab.id === "glossary" && showTermCount(runState)}
              <span class="sidebar-item__meta">
                {termCount} {termCount === 1 ? "term" : "terms"}
              </span>
            {/if}
          </Button>
        {/each}
      </section>

      <section
        class="sidebar-group"
        aria-label="Discovery"
        data-testid="discover-agents"
      >
        <div class="sidebar-group__title">
          <span>Discovery</span>
        </div>
        {#each DISCOVER_AGENTS as agent (agent.id)}
          {@const status = discover.agent(agent.id)?.state ?? "idle"}
          {@const runState = agentRun(agent.id)}
          {@const lastRun = agentLastRun(agent.id)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(agent.id)}
            data-testid="discover-agent-tab"
            data-agent={agent.id}
            data-state={status}
            data-run-state={runState}
            data-command={`discover.agent.${agent.id}`}
            title={agent.command}
            onclick={() => open("discover", agent.id, "agent", agent.id, agent.label)}
          >
            {@render entryLabel(agent.label, lastRun)}
          </Button>
        {/each}
      </section>

      {#if discover.hasArtifacts}
      <section class="sidebar-group" aria-label="Skills">
        <div class="sidebar-group__title">
          <span>Skills</span>
        </div>
        {#each SKILL_TABS as tab (tab.id)}
          {@const state = tab.skill === null ? "generated" : skillState(tab.skill)}
          {@const runState = tabRun(tab)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(tab.id)}
            data-testid="discover-tab"
            data-tab={tab.id}
            data-skill={tab.skill ?? undefined}
            data-state={state}
            data-run-state={runState}
            data-command={`discover.tab.${tab.id}`}
            onclick={() => open("discover", tab.id, "skill", tab.skill ?? tab.id, tab.label)}
          >
            {@render entryLabel(tab.label, tabLastRun(tab))}
            {#if state !== "generated"}
              <span
                class="sidebar-item__meta"
                data-tone={state === "missing" ? "error" : state === "edited" ? "warning" : undefined}
              >
                {state === "pending" ? "Not generated yet" : state}
              </span>
            {/if}
          </Button>
        {/each}
      </section>
      {/if}

      {#if discover.displayedWarnings.length > 0}
        <section class="sidebar-group sidebar-group--separated" aria-label="Warnings">
          <div class="sidebar-group__title">
            <span>Warnings</span>
            <span>{discover.displayedWarnings.length}</span>
          </div>
          <Button
            bare
            class="sidebar-item"
            data-command="open.discover.warnings"
            onclick={() => open("discover", "warnings", "warnings", "warnings", "Warnings")}
          >
            <span class="sidebar-item__label">Review warnings</span>
          </Button>
        </section>
      {/if}
    {:else}
      <section
        class="sidebar-group"
        aria-label="Delivery mode"
        data-testid="sidebar-delivery-mode"
        title={delivery.reason ?? undefined}
      >
        <div class="sidebar-group__title">Delivery mode</div>
        <Button
          bare
          class="sidebar-delivery"
          role="switch"
          aria-checked={delivery.shown === "pull-request" ? "true" : "false"}
          aria-label={`Delivery mode: ${DELIVERY_MODE_LABELS[delivery.shown]}`}
          data-mode={delivery.shown}
          data-testid="delivery-mode-toggle"
          disabled={delivery.disabled}
          title={`Switch to ${DELIVERY_MODE_LABELS[delivery.other]}`}
          onclick={() => delivery.choose(delivery.other)}
        >
          <span
            class="sidebar-delivery__option"
            data-testid="delivery-mode-merge-label"
            data-active={delivery.shown === "merge" ? "true" : "false"}
          >
            {DELIVERY_MODE_LABELS.merge}
          </span>
          <span class="sidebar-delivery__track" data-testid="delivery-mode-track" aria-hidden="true">
            <span class="sidebar-delivery__thumb" data-testid="delivery-mode-thumb"></span>
          </span>
          <span
            class="sidebar-delivery__option"
            data-testid="delivery-mode-pull-request-label"
            data-active={delivery.shown === "pull-request" ? "true" : "false"}
          >
            {DELIVERY_MODE_LABELS["pull-request"]}
          </span>
        </Button>
        {#if delivery.saving}
          <p class="sidebar-empty" data-testid="delivery-mode-saving">Saving…</p>
        {/if}
        {#if delivery.disabled && delivery.reason !== null}
          <p class="sidebar-empty" data-testid="delivery-mode-reason">{delivery.reason}</p>
        {/if}
        {#if delivery.error !== null}
          <p class="sidebar-empty" role="alert" data-testid="delivery-mode-error">
            {delivery.error}
          </p>
        {/if}
        <SaveFeedback scope={DELIVERY_FEEDBACK_SCOPE} />
      </section>

      <section
        class="sidebar-group"
        aria-label="Background agents"
        data-testid="sidebar-background-agents"
      >
        <div class="sidebar-group__title">Background agents</div>
        {#each agents.descriptors as descriptor (descriptor.id)}
          {@const snapshot = agents.snapshot(descriptor.id)}
          {@const runState = agentRunState(descriptor.id)}
          {@const gateReason =
            snapshot?.availability?.state === "disabled"
              ? (snapshot.availability.reason ?? null)
              : null}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(descriptor.tab.id) ? "true" : undefined}
            aria-label={`${descriptor.label} (${modeLabel})`}
            aria-disabled={gateReason !== null ? "true" : undefined}
            title={gateReason ?? undefined}
            data-command={`open.devboard.${descriptor.id}`}
            data-testid={`open-devboard-${descriptor.id}`}
            data-run-state={runState}
            onclick={() =>
              open(
                "devboard",
                descriptor.tab.id,
                descriptor.tab.kind,
                descriptor.tab.id,
                descriptor.tab.title,
              )}
          >
            <span class="sidebar-item__label">{descriptor.label}</span>
            {#if gateReason !== null}
              <span class="sr-only" data-testid={`agent-gate-${descriptor.id}`}>
                {gateReason}
              </span>
            {/if}
            <span class="sidebar-item__meta" data-testid={`agent-count-${descriptor.id}`}>
              {agents.count(descriptor.id)}
            </span>
            <span
              class="badge"
              data-tone={statusTone(snapshot?.lifecycle ?? "stopped")}
              data-testid={`agent-state-${descriptor.id}`}
              data-state={snapshot?.lifecycle ?? "stopped"}
              data-run-state={runState}
            >
              {snapshot?.lifecycle ?? "stopped"}
            </span>
            {#if runState === "answer"}
              <span class="badge" data-tone={runStateTone("answer")} data-testid="run-state-badge">
                answer
              </span>
            {/if}
          </Button>
        {/each}
      </section>

      <section class="sidebar-group" aria-label="Devboard sections">
        {#each DEVBOARD_SIDEBAR as entry (entry.id)}
          <Button
            bare
            class="sidebar-item"
            aria-current={isActive(entry.tab.id)}
            data-testid="devboard-tab"
            data-command={entry.command}
            onclick={() =>
              open("devboard", entry.tab.id, entry.tab.kind, entry.tab.resourceId, entry.tab.title)}
          >
            <span class="sidebar-item__label">{entry.label}</span>
          </Button>
        {/each}
      </section>
    {/if}
  </div>
</aside>
