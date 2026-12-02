<script lang="ts">
  import { issues } from "../issues.svelte";
  import { versionLabel } from "../issues-label";
  import { statusTone } from "../status-tone";
  import Button from "./ui/button.svelte";
  import IssuesAgentLog from "./IssuesAgentLog.svelte";
  import PageHeader from "./ui/page-header.svelte";

  function runStatus(runId: string): string {
    return issues.runs.find((run) => run.runId === runId)?.status ?? "unknown";
  }
</script>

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
