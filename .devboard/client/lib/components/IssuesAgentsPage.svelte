<script lang="ts">
  import { issues } from "../issues.svelte";
  import { askingLabel, versionLabel } from "../issues-label";
  import { elapsedLabel } from "../issues-elapsed";
  import type { WorkspaceTab } from "../layout.svelte";
  import { issueTitle, issueUrl, openAgent, startedClock } from "../issues-page-text";
  import Button from "./ui/button.svelte";
  import IssuesAgentLog from "./IssuesAgentLog.svelte";
  import IssuesQuestion from "./IssuesQuestion.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    openTab?: (tab: WorkspaceTab) => void;
    openOverview: () => void;
  }

  let { openTab, openOverview }: Props = $props();

  const agents = $derived(issues.agents);
  const asking = $derived(agents.filter((agent) => agent.question !== null).length);

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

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
              onclick={() => openAgent(openTab, agent.runId, agent.issueNumber)}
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
