<script lang="ts">
  import { connection } from "../connection.svelte";
  import { issues, isGoalIssue } from "../issues.svelte";
  import { askingLabel, versionLabel } from "../issues-label";
  import { isProcessing, queueCounts, queueRowState, queueSummary } from "../issues-queue";
  import { elapsedLabel } from "../issues-elapsed";
  import type { WorkspaceTab } from "../layout.svelte";
  import { statusTone } from "../status-tone";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import DraftsPage from "./DraftsPage.svelte";
  import IssuesAgentFocus from "./IssuesAgentFocus.svelte";
  import IssuesAgentLog from "./IssuesAgentLog.svelte";
  import IssuesQuestion from "./IssuesQuestion.svelte";
  import PageHeader from "./ui/page-header.svelte";
  import { pollStatus, pollingPaused } from "../poll-status";
  import Bot from "lucide-svelte/icons/bot";

  interface Props {
    tab: WorkspaceTab | null;
    openTab?: (tab: WorkspaceTab) => void;
    closeTab?: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  const page = $derived(
    tab?.kind === "drafts"
      ? "drafts"
      : tab?.kind === "queue"
        ? "queue"
        : tab?.kind === "runs"
          ? "runs"
          : tab?.kind === "agents"
            ? "agents"
            : tab?.kind === "agent"
              ? "agent"
              : "overview",
  );

  const queueState = $derived(queueCounts(issues.queue));
  const polled = $derived(
    (issues.snapshot?.sync?.lastSyncAt ?? null) !== null ||
      (issues.snapshot?.poll?.lastPollAt ?? null) !== null,
  );
  const agents = $derived(issues.agents);
  const asking = $derived(agents.filter((agent) => agent.question !== null).length);

  let selectedRunId = $state<string | null>(null);
  // The newest selection wins; when that run ends, the first live agent takes
  // the output pane so it never shows a stale stream.
  const selectedAgent = $derived(
    agents.find((agent) => agent.runId === selectedRunId) ?? agents[0] ?? null,
  );

  let now = $state(Date.now());
  const poll = $derived(pollStatus(issues.snapshot, now));
  // Poll fields belong to a live worker. A stopped family leaves the newest
  // state on disk for history, and its last poll error is not a current
  // failure; the dashboard's own tracker sync reports while stopped. A paused
  // worker makes no tracker read either, so its frozen poll is history too and
  // the same sync reports while the pause holds.
  const workerLive = $derived(
    (issues.snapshot?.enabled ?? false) &&
      (issues.snapshot?.lifecycle ?? "stopped") !== "stopped" &&
      !pollingPaused(issues.snapshot),
  );
  // The Overview shows one tracker error, whichever half of the product read
  // the origin: a live worker's poll, or the dashboard's own sync while the
  // worker is stopped. Its text names the forge, the operation, and the cause.
  const trackerError = $derived(
    workerLive
      ? (issues.snapshot?.poll?.error ?? null)
      : (issues.snapshot?.sync?.error ?? null),
  );
  $effect(() => {
    if (page !== "agents" && page !== "overview") return;
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  /**
   * The issue's name on every agent surface. The open-issues queue drops an
   * issue as soon as it closes, and a run that closed its own issue is still
   * finishing after that: the title its record kept names the row instead of
   * a bare `Issue <number>` placeholder.
   */
  function issueTitle(number: number): string {
    return agentTitle(number) ?? `Issue ${number}`;
  }

  /**
   * The tracker's own title, or null when the read supplied none. The overview
   * row never draws the `Issue <n>` fallback, because it repeats the row's own
   * issue number; a titleless read keeps the strip and names the issue in the
   * select control's accessible name instead.
   */
  function trackerTitle(number: number): string | null {
    const title = issues.queue.find((issue) => issue.number === number)?.title?.trim();
    return title === undefined || title.length === 0 ? null : title;
  }

  /**
   * The name a live run's issue keeps: the tracker's own while the open queue
   * lists it, else the title the run started with. The queue drops an issue the
   * moment it closes, and a run that closed its own issue is still finishing,
   * so the agent's record is what keeps the row from going titleless.
   */
  function agentTitle(number: number): string | null {
    const tracker = trackerTitle(number);
    if (tracker !== null) return tracker;
    const carried = issues.agents.find((agent) => agent.issueNumber === number)?.title?.trim();
    return carried === undefined || carried.length === 0 ? null : carried;
  }

  function issueUrl(number: number): string {
    return issues.queue.find((issue) => issue.number === number)?.url ?? "";
  }

  function startedClock(startedAt: string): string {
    const start = new Date(startedAt);
    if (Number.isNaN(start.getTime())) return startedAt;
    return start.toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  }

  function openAgent(runId: string, issueNumber: number): void {
    openTab?.({
      id: `agent:${runId}`,
      kind: "agent",
      resourceId: runId,
      title: `#${issueNumber} ${issueTitle(issueNumber)}`,
    });
  }

  function closeFocus(current: WorkspaceTab): void {
    closeTab?.(current);
  }

  function openRuns(): void {
    openTab?.({ id: "runs", kind: "runs", resourceId: "runs", title: "Runs" });
  }

  function openOverview(): void {
    openTab?.({ id: "overview", kind: "overview", resourceId: "overview", title: "Overview" });
  }

  function runStatus(runId: string): string {
    return issues.runs.find((run) => run.runId === runId)?.status ?? "unknown";
  }
</script>

{#if page === "overview"}
  <section class="issues-overview" data-testid="issues-overview" aria-label="Issues overview">
    <PageHeader
      flat
      eyebrow="Issues"
      title="Overview"
      subtitle={issues.repoLabel}
      testid="issues-overview-header"
    />

    <div class="issues-overview__body">
      <div class="issues-overview__side" data-testid="issues-overview-side">
      <section class="panel">
        <div class="panel__header">
          <h2 class="panel__title">Automation</h2>
          <span
            class="panel__subtitle issues-poll"
            data-tone={poll.tone}
            data-testid="issues-poll"
            title={poll.title}
          >
            <span class="issues-poll__dot" aria-hidden="true"></span>
            <span class="issues-poll__label" data-testid="issues-poll-text">{poll.text}</span>
          </span>
        </div>
        <div class="panel__body stack-sm">
          <div class="toolbar">
            <CommandButton
              variant="default"
              label="Start"
              evidence={() => issues.startEvidence}
              refusal={() => issues.startAnswerRevision}
              command={() => issues.start()}
              data-testid="issues-start"
              data-command="issues.start"
              disabled={!issues.canStart}
            >
              Start
            </CommandButton>
            <CommandButton
              variant="outline"
              label="Pause"
              evidence={() => issues.lifecycle}
              refusal={() => connection.refusalRevision("pauseIssues")}
              command={() => issues.pause()}
              data-testid="issues-pause"
              data-command="issues.pause"
              disabled={!issues.canPause}
            >
              Pause
            </CommandButton>
            <CommandButton
              variant="outline"
              label="Resume"
              evidence={() => issues.lifecycle}
              refusal={() => connection.refusalRevision("resumeIssues")}
              command={() => issues.resume()}
              data-testid="issues-resume"
              data-command="issues.resume"
              disabled={!issues.canResume}
            >
              Resume
            </CommandButton>
            <CommandButton
              variant="destructive"
              label="Stop"
              evidence={() => issues.lifecycle}
              refusal={() => connection.refusalRevision("stopIssues")}
              command={() => issues.stop()}
              data-testid="issues-stop"
              data-command="issues.stop"
              disabled={!issues.canStop}
            >
              Stop
            </CommandButton>
            <CommandButton
              variant="outline"
              label="Check now"
              evidence={() => issues.snapshot}
              refusal={() => connection.refusalRevision("checkIssues")}
              command={() => issues.check()}
              data-testid="issues-check-now"
              data-command="issues.check"
              disabled={!issues.canCheck}
            >
              Check now
            </CommandButton>
          </div>
          <dl class="issues-facts">
            <div>
              <dt>Worker</dt>
              <dd class="mono" data-testid="issues-worker-pid">
                {issues.snapshot?.worker === null || issues.snapshot?.worker === undefined
                  ? "none"
                  : `pid ${issues.snapshot.worker.pid} · ${versionLabel(issues.snapshot.worker.harnessVersion)}`}
              </dd>
            </div>
            <div>
              <dt>Agents</dt>
              <dd data-testid="issues-running-agents">{agents.length} running</dd>
            </div>
            <div>
              <dt>Queue</dt>
              <dd>{issues.pending} pending · {issues.queue.length} open</dd>
            </div>
            <div>
              <dt>Cooldowns</dt>
              <dd class="mono" data-testid="issues-cooldowns">
                {issues.cooldownCount} cooling · earliest {issues.earliestCooldown ?? "none"}
              </dd>
            </div>
          </dl>
          {#if issues.deferral !== null}
            <p class="issues-notice" data-testid="issues-deferral" role="status">
              {issues.deferral}
            </p>
          {/if}
          {#if issues.notice !== null}
            <p class="issues-notice" data-testid="issues-notice" role="status">{issues.notice}</p>
          {/if}
          {#if issues.startError !== null}
            <p class="issues-error" data-testid="issues-start-error" role="alert">
              {issues.startError}
            </p>
          {/if}
          {#if trackerError !== null}
            <p class="issues-error" data-testid="issues-poll-error" role="alert">
              {trackerError}
            </p>
          {/if}
          {#if workerLive &&
            issues.snapshot?.lastError != null &&
            issues.snapshot.lastError !== issues.snapshot.poll?.error}
            <p class="issues-error" data-testid="issues-error" role="alert">
              {issues.snapshot.lastError}
            </p>
          {/if}
        </div>
      </section>

      <section class="panel">
        <div class="panel__header">
          <h2 class="panel__title">Running agents</h2>
          {#if asking > 0}
            <span
              class="badge"
              data-tone="warning"
              data-testid="issues-overview-asking"
              title={askingLabel(asking)}
            >
              {askingLabel(asking)}
            </span>
          {/if}
        </div>
        <div class="panel__body panel__body--flush">
          <ol class="issues-agent-summary" data-testid="issues-agent-summary">
            {#each agents as agent (agent.runId)}
              {@const issueHref = issueUrl(agent.issueNumber)}
              {@const title = agentTitle(agent.issueNumber)}
              <li class="issues-agent-summary__item">
                <div
                  class="issues-agent-row"
                  data-run={agent.runId}
                  data-issue={agent.issueNumber}
                  title={title ?? undefined}
                  data-current={selectedAgent?.runId === agent.runId ? "true" : undefined}
                >
                  {#if issueHref}
                    <a
                      class="issues-agent-row__issue mono"
                      data-testid="issues-agent-row-issue"
                      href={issueHref}
                      target="_blank"
                      rel="noreferrer"
                      aria-label={`Open issue #${agent.issueNumber}${title === null ? "" : `: ${title}`}`}
                    >
                      #{agent.issueNumber}
                    </a>
                  {:else}
                    <span class="issues-agent-row__issue mono" data-testid="issues-agent-row-issue">
                      #{agent.issueNumber}
                    </span>
                  {/if}
                  <Button
                    bare
                    class="issues-agent-row__open"
                    data-command="issues.agent.open"
                    data-run={agent.runId}
                    data-issue={agent.issueNumber}
                    aria-label={`Show issue #${agent.issueNumber}${title === null ? "" : `: ${title}`}`}
                    aria-current={selectedAgent?.runId === agent.runId ? "true" : undefined}
                    onclick={() => (selectedRunId = agent.runId)}
                  >
                    {#if title !== null}
                      <span class="issues-agent-row__title">{title}</span>
                    {/if}
                    <span class="issues-agent-row__meta">
                      {#if agent.question !== null}
                        <span class="badge" data-tone="warning">needs answer</span>
                      {/if}
                      <span
                        class="issues-version mono"
                        data-testid="issues-agent-row-version"
                        data-run={agent.runId}
                        title={`Worker ${versionLabel(issues.versionForRun(agent.runId))}`}
                      >
                        {versionLabel(issues.versionForRun(agent.runId))}
                      </span>
                      <span class="issues-agent-row__sep" aria-hidden="true">·</span>
                      <span
                        class="issues-agent-row__elapsed mono"
                        data-testid="issues-agent-row-elapsed"
                        data-run={agent.runId}
                        title={`Started ${startedClock(agent.startedAt)}`}
                      >
                        {elapsedLabel(agent.startedAt, now, "compact")}
                      </span>
                    </span>
                  </Button>
                  <!-- The server's answer for this issue, accepted or refused: a
                       refusal releases the label on the frame that carries it. -->
                  <CommandButton
                    bare
                    label="Close"
                    evidence={() => issues.closeRevision(agent.issueNumber)}
                    command={() => issues.closeIssue(agent.issueNumber)}
                    class="issues-agent-row__close"
                    data-testid="issues-close-issue"
                    data-issue={agent.issueNumber}
                    title={`Close issue #${agent.issueNumber} as not planned`}
                    aria-label={`Close issue #${agent.issueNumber}`}
                    disabled={!issues.canClose(agent.issueNumber)}
                  >
                    Close
                  </CommandButton>
                </div>
              </li>
            {:else}
              <li class="issues-agent-summary__empty">
                <span class="issues-agent-summary__empty-icon" aria-hidden="true">
                  <Bot size={20} />
                </span>
                <p class="issues-agent-summary__empty-title">No agents running</p>
                <p class="issues-agent-summary__empty-copy">Started agents appear here.</p>
              </li>
            {/each}
          </ol>
        </div>
      </section>
      </div>

      {#if selectedAgent !== null}
        <section
          class="panel issues-agent-output"
          data-testid="issues-overview-output"
          data-run={selectedAgent.runId}
          data-issue={selectedAgent.issueNumber}
        >
          <div class="panel__header">
            <h2 class="panel__title" data-testid="issues-overview-output-title">
              #{selectedAgent.issueNumber} · {issueTitle(selectedAgent.issueNumber)}
            </h2>
          </div>
          <div class="panel__body stack-sm">
            <IssuesAgentLog
              lines={issues.activityFor(selectedAgent.runId)}
              testid="issues-overview-activity"
              runId={selectedAgent.runId}
            />
            {#if selectedAgent.question}
              <IssuesQuestion
                runId={selectedAgent.runId}
                question={selectedAgent.question}
                answerRevision={() => issues.answerRevision(selectedAgent.runId)}
                testid="issues-overview-question"
              />
            {/if}
          </div>
        </section>
      {:else}
        <section class="panel" data-testid="issues-overview-output">
          <div class="panel__header">
            <h2 class="panel__title">Agent output</h2>
            <span class="panel__subtitle">No active run</span>
          </div>
          <div class="panel__body">
            <p class="muted">No issue is running.</p>
          </div>
        </section>
      {/if}
    </div>
  </section>
{:else if page === "agents"}
  <section class="issues-agents-page" data-testid="issues-agents-page" aria-label="Running agents">
    <PageHeader
      eyebrow="Issues"
      title="Agents"
      subtitle={issues.repoLabel}
      testid="issues-agents-header"
    >
      {#snippet meta()}
        <span class="badge" data-tone="accent" data-testid="issues-agents-count">
          {agents.length} running
        </span>
        {#if asking > 0}
          <span class="badge" data-tone="warning" data-testid="issues-agents-asking">
            {askingLabel(asking)}
          </span>
        {/if}
        {#if (issues.snapshot?.workers ?? []).length > 0}
          <span class="issues-workers" data-testid="issues-workers" aria-label="Live workers">
            {#each issues.snapshot?.workers ?? [] as worker (worker.pid)}
              <span
                class="mono"
                data-testid="issues-worker"
                data-version={versionLabel(worker.version)}
                data-pid={worker.pid}
              >
                {versionLabel(worker.version)}
              </span>
            {/each}
          </span>
        {/if}
      {/snippet}
    </PageHeader>
    {#if agents.length === 0}
      <section class="panel issues-agents-empty" data-testid="issues-agents-empty">
        <div class="panel__body stack-sm">
          <h2 class="issues-agents-empty__title">No agents running</h2>
          <p class="muted">Start the issues worker from Overview to see agents here.</p>
          <div class="toolbar">
            <Button
              variant="outline"
              data-testid="issues-agents-overview"
              data-command="open.issues.overview"
              onclick={openOverview}
            >
              Open Overview
            </Button>
          </div>
        </div>
      </section>
    {:else}
      <div class="issues-agent-grid" data-testid="issues-agents">
        {#each agents as agent (agent.runId)}
          {@const status = issues.statusFor(agent.runId)}
          {@const title = issueTitle(agent.issueNumber)}
          {@const issueHref = issueUrl(agent.issueNumber)}
          <article
            class="issues-agent"
            data-testid="issues-agent"
            data-issue={agent.issueNumber}
            data-run={agent.runId}
            data-status={status}
            data-asked={agent.question ? "true" : undefined}
            aria-labelledby={`issues-agent-title-${agent.issueNumber}`}
          >
            <header class="issues-agent__head">
              {#if issueHref}
                <a
                  class="issues-agent__issue mono"
                  href={issueHref}
                  target="_blank"
                  rel="noreferrer"
                  aria-label={`Open issue #${agent.issueNumber}: ${title}`}
                >
                  #{agent.issueNumber}
                </a>
              {:else}
                <span class="issues-agent__issue mono">#{agent.issueNumber}</span>
              {/if}
              <Button
                variant="outline"
                data-testid="issues-agent-open"
                data-run={agent.runId}
                data-command="issues.agent.open"
                onclick={() => openAgent(agent.runId, agent.issueNumber)}
              >
                Focus
              </Button>
            </header>
            <h2 class="issues-agent__title" id={`issues-agent-title-${agent.issueNumber}`} title={title}>
              {title}
            </h2>
            <p class="issues-agent__meta mono" title={`Started ${agent.startedAt}`}>
              <span
                class="issues-version"
                data-testid="issues-agent-version"
                data-run={agent.runId}
              >
                worker {versionLabel(issues.versionForRun(agent.runId))}
              </span>
              <span aria-hidden="true">·</span>
              <span>{elapsedLabel(agent.startedAt, now, "precise")} elapsed</span>
              <span aria-hidden="true">·</span>
              <span>started {startedClock(agent.startedAt)}</span>
            </p>
            <div class="issues-agent__activity">
              <p class="issues-agent__activity-label">Latest activity</p>
              <IssuesAgentLog
                lines={issues.activityFor(agent.runId)}
                testid="issues-agent-activity"
                runId={agent.runId}
              />
            </div>
            {#if agent.question}
              <IssuesQuestion
                runId={agent.runId}
                question={agent.question}
                answerRevision={() => issues.answerRevision(agent.runId)}
                testid="issues-agent-question"
              />
            {/if}
          </article>
        {/each}
      </div>
    {/if}
  </section>
{:else if page === "agent" && tab !== null}
  <IssuesAgentFocus {tab} close={() => closeFocus(tab)} openRuns={openRuns} />
{:else if page === "queue"}
  <section class="issues-queue-page" aria-label="Open issues">
    <PageHeader flat title="Open issues" subtitle={issues.repoLabel} testid="issues-queue-header">
      {#snippet actions()}
        <span
          class="badge"
          data-tone={statusTone(queueState.working > 0 ? "running" : "pending")}
          data-testid="issues-queue-summary"
        >
          {queueSummary(queueState)}
        </span>
      {/snippet}
    </PageHeader>
    <div class="panel">
      <div class="panel__header">
        <h2 class="panel__title">Queue</h2>
      </div>
      <div class="panel__body panel__body--flush">
        <ol class="issues-queue" data-testid="issues-queue">
          {#each issues.queue as issue (issue.number)}
            {@const state = queueRowState(issue)}
            <li
              class="issues-queue__item"
              data-testid="issues-queue-item"
              data-number={issue.number}
              data-goal={isGoalIssue(issue)}
              data-processing={isProcessing(issue)}
            >
              <a
                class="issues-queue__number mono"
                href={issue.url}
                target="_blank"
                rel="noreferrer"
                title={`Open issue #${issue.number} on the tracker`}
              >
                #{issue.number}
              </a>
              <span class="issues-queue__title" title={issue.title}>{issue.title}</span>
              <span class="issues-queue__meta">
                {#if isGoalIssue(issue)}
                  <span class="badge" data-tone="accent" data-testid="issues-goal-badge">goal</span>
                {/if}
                <span
                  class="badge"
                  data-tone={statusTone(state)}
                  data-testid={`issues-${state}-marker`}
                >
                  {state}
                </span>
              </span>
            </li>
          {:else}
            <li class="issues-queue__empty muted">
              {polled ? "No open issues." : "No open issues have been polled yet."}
            </li>
          {/each}
        </ol>
      </div>
    </div>
  </section>
{:else if page === "drafts"}
  <DraftsPage />
{:else}
  <section class="issues-runs-page" aria-label="Issues runs">
    <PageHeader flat title="Runs" subtitle={issues.repoLabel} testid="issues-runs-header" />
    <div class="panel">
      <div class="panel__header">
        <h2 class="panel__title">Run history</h2>
        <span class="panel__subtitle">Newest 50 plus every running run</span>
      </div>
      <div class="panel__body panel__body--flush">
        <ol class="issues-runs" data-testid="issues-runs">
          {#each issues.runs as run (run.runId)}
            <li>
              <Button
                bare
                class="issues-run"
                data-testid="issues-run"
                data-run={run.runId}
                data-status={run.status}
                data-command="issues.run.open"
                aria-current={issues.selectedRun === run.runId}
                onclick={() => issues.openRun(run.runId)}
              >
                <span class="mono">{run.runId}</span>
                <span class="badge" data-tone={statusTone(run.status)}>
                  {run.status}
                </span>
                <span class="issues-version mono" data-testid="issues-run-version" data-run={run.runId}>
                  {versionLabel(run.harnessVersion)}
                </span>
                <span class="muted">{run.issueNumbers.map((number) => `#${number}`).join(" ")}</span>
              </Button>
            </li>
          {:else}
            <li class="muted">No runs yet.</li>
          {/each}
        </ol>
        {#if issues.run !== null}
          <div class="issues-run-detail" data-testid="issues-run-detail" data-run={issues.run.runId}>
            <div class="toolbar toolbar--between">
              <h3 class="mono">{issues.run.runId}</h3>
              <span class="badge" data-tone={statusTone(runStatus(issues.run.runId))}>
                {runStatus(issues.run.runId)}
              </span>
            </div>
            <p class="muted mono">{issues.run.cwd}</p>
            <p class="muted mono" data-testid="issues-run-version-detail">
              worker pid {issues.run.workerPid} · harness {versionLabel(issues.run.harnessVersion)}
            </p>
            <p class="muted">{issues.run.issues.map((issue) => `#${issue.number}`).join(" ")}</p>
            <IssuesAgentLog
              lines={issues.run.activityLines}
              testid="issues-run-activity"
              runId={issues.run.runId}
            />
          </div>
        {:else if issues.selectedRun !== null && issues.missingRun === issues.selectedRun}
          <div
            class="issues-run-detail"
            data-testid="issues-run-unavailable"
            data-run={issues.selectedRun}
          >
            <p class="muted">This run is no longer available in run history.</p>
          </div>
        {:else if issues.selectedRun !== null}
          <div
            class="issues-run-detail"
            data-testid="issues-run-loading"
            data-run={issues.selectedRun}
          >
            <p class="muted">Loading the run from history…</p>
          </div>
        {/if}
      </div>
    </div>
  </section>
{/if}
