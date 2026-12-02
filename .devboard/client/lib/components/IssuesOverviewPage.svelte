<script lang="ts">
  import { connection } from "../connection.svelte";
  import { issues } from "../issues.svelte";
  import { askingLabel, versionLabel } from "../issues-label";
  import { elapsedLabel } from "../issues-elapsed";
  import { pollStatus, pollingPaused } from "../poll-status";
  import { agentTitle, issueTitle, issueUrl, startedClock } from "../issues-page-text";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import IssuesAgentLog from "./IssuesAgentLog.svelte";
  import IssuesQuestion from "./IssuesQuestion.svelte";
  import PageHeader from "./ui/page-header.svelte";
  import Bot from "lucide-svelte/icons/bot";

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
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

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
