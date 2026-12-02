<script lang="ts">
  import { issues, isGoalIssue } from "../issues.svelte";
  import {
    isProcessing,
    queueCounts,
    queueRowState,
    queueSummary,
  } from "../issues-queue";
  import { statusTone } from "../status-tone";
  import PageHeader from "./ui/page-header.svelte";

  const queueState = $derived(queueCounts(issues.queue));
  const polled = $derived(
    (issues.snapshot?.sync?.lastSyncAt ?? null) !== null ||
      (issues.snapshot?.poll?.lastPollAt ?? null) !== null,
  );
</script>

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
