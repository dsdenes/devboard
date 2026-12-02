<script lang="ts">
  import { flow } from "./lib/flow.svelte";
  import { isHttpUrl, outputTail } from "./lib/flow-presentation";
  import { verificationTone } from "./lib/status-tone";
  import type { FlowCheckpoint, FlowFile, FlowWidget } from "./lib/types";
  import AgentActivityBar from "./lib/components/AgentActivityBar.svelte";
  import CommandButton from "./lib/components/CommandButton.svelte";
  import DecisionBoard from "./lib/components/DecisionBoard.svelte";
  import FlowQuestion from "./lib/components/FlowQuestion.svelte";
  import IssuesAgentLog from "./lib/components/IssuesAgentLog.svelte";
  import Button from "./lib/components/ui/button.svelte";

  interface Props {
    openWidget: (entry: FlowWidget) => void;
    openFile: (file: FlowFile) => void;
    openCheckpoint: (entry: FlowCheckpoint) => void;
  }

  let { openWidget, openFile, openCheckpoint }: Props = $props();

  const pendingSteering = $derived(flow.steering.filter((note) => note.status === "new").length);
  const overviewBarState = $derived(
    flow.status === "running"
      ? ("running" as const)
      : flow.status === "stopped"
        ? ("stopped" as const)
        : ("idle" as const),
  );
  const overviewBarStartedAt = $derived(
    overviewBarState === "running" ? flow.implementationStartedAt : null,
  );
  const streamIdentity = $derived(flow.sessionId ?? flow.implementationStartedAt ?? "flow");
</script>

<div class="flow-implementation" data-testid="flow-implementation" data-status={flow.status}>
  <AgentActivityBar
    identity="flow:implementation"
    label="Flow implementation"
    status={overviewBarState}
    activity={flow.activity}
    startedAt={overviewBarStartedAt}
    waiting={flow.question !== null}
  >
    {#snippet control()}
      <CommandButton
        variant="default"
        label="Start implementation"
        evidence={() => flow.status}
        command={() => flow.startImplementation()}
        data-command="flow.start"
        data-testid="start-flow-implementation"
        title={flow.startDisabled ? "A flow goal and an idle session are required." : undefined}
        disabled={flow.startDisabled}
      >
        Start implementation
      </CommandButton>
      <CommandButton
        variant="destructive"
        label="Stop implementation"
        evidence={() => flow.status}
        command={() => flow.stopImplementation()}
        data-command="flow.stop"
        data-testid="stop-flow-implementation"
        disabled={flow.stopDisabled}
      >
        Stop implementation
      </CommandButton>
    {/snippet}
  </AgentActivityBar>

  <div class="flow-implementation__split">
    <section class="panel flow-implementation__stream" data-testid="flow-stream-pane">
      <div class="panel__header">
        <h2 class="panel__title">Stream</h2>
        {#if flow.status !== "none"}
          <span class="badge" data-tone={overviewBarState === "running" ? "accent" : undefined}>
            {flow.status}
          </span>
        {/if}
      </div>
      <div class="panel__body flow-stream__body">
        <IssuesAgentLog lines={flow.activity} testid="flow-stream-scroll" identity={streamIdentity} />
      </div>
    </section>

    <div class="flow-implementation__tracker" data-testid="flow-tracker-scroll">
      {#if flow.question !== null}
        <section class="panel" data-testid="flow-question-section">
          <div class="panel__header">
            <h2 class="panel__title">Implementation question</h2>
          </div>
          <div class="panel__body">
            <FlowQuestion
              pending={flow.question}
              target="implementation"
              testid="flow-question"
            />
          </div>
        </section>
      {/if}

      <DecisionBoard decisions={flow.decisions} restoring={flow.restoring} />

      <section class="panel" data-testid="flow-steering">
        <div class="panel__header">
          <h2 class="panel__title">Steering</h2>
          <span
            class="panel__subtitle steering-state"
            data-testid="flow-steering-state"
            data-state={flow.steeringMerged
              ? "merged"
              : pendingSteering > 0
                ? "waiting"
                : flow.steering.length > 0
                  ? "read"
                  : "empty"}
          >
            {#if flow.steeringMerged}
              Session merged; no commit will read notes
            {:else if pendingSteering > 0}
              {pendingSteering} note{pendingSteering === 1 ? "" : "s"} waiting for the next commit
            {:else if flow.steering.length > 0}
              All notes read
            {:else}
              Read at the next commit
            {/if}
          </span>
        </div>
        <div class="panel__body stack-sm">
          <div class="steering-composer">
            <textarea
              id="flow-steering-text"
              class="textarea"
              data-testid="flow-steering-text"
              placeholder="Steer the implementation"
              aria-label="Steering note"
              disabled={flow.restoring}
              bind:value={flow.steeringDraft}
            ></textarea>
            <div class="steering-composer__actions">
              <CommandButton
                variant="default"
                label="Send"
                evidence={() => flow.steering.length}
                command={() => flow.sendSteering()}
                data-command="flow.steering.send"
                data-testid="send-flow-steering"
                disabled={flow.steeringDisabled}
              >
                Send
              </CommandButton>
            </div>
          </div>
          {#each flow.steering as note (note.id)}
            <div class="steering-note" data-testid="flow-steering-note" data-status={note.status}>
              <div class="steering-meta">
                <span>{note.source}</span>
                <span>{note.timestamp}</span>
                <span>{note.status}</span>
              </div>
              <p style="margin: 2px 0 0;">{note.text}</p>
            </div>
          {:else}
            <p class="empty">No steering notes yet.</p>
          {/each}
        </div>
      </section>

      <section class="panel" data-testid="flow-widgets-section">
        <div class="panel__header">
          <h2 class="panel__title">Change widgets</h2>
          <span class="muted">{flow.widgets.length}</span>
        </div>
        <div class="panel__body panel__body--flush">
          {#each flow.widgets as widget (widget.id)}
            <div
              class="flow-widget"
              data-testid="flow-widget"
              data-widget-id={widget.id}
              data-accepted={widget.accepted ? "true" : "false"}
              data-category={widget.category}
              data-command={`flow.widget.open.${widget.id}`}
            >
              <span class="badge" data-tone="accent" data-category={widget.category}>
                {widget.category}
              </span>
              <Button
                bare
                type="button"
                class="sidebar-item grow"
                data-testid="flow-widget-open"
                data-command={`flow.widget.open.${widget.id}`}
                onclick={() => openWidget(widget)}
              >
                <span class="sidebar-item__label">{widget.concept}</span>
                <span class="muted" style="max-width: 40%; overflow: hidden; text-overflow: ellipsis;">
                  {widget.summary}
                </span>
                <span class="mono muted">{widget.files.length} files</span>
              </Button>
              <label class="row-sm" style="gap: 4px;">
                <input
                  type="checkbox"
                  checked={widget.accepted}
                  data-testid="flow-widget-accept"
                  data-command={`flow.widget.accept.${widget.id}`}
                  onchange={() => flow.toggleWidget(widget)}
                />
                <span class="muted">accepted</span>
              </label>
              <CommandButton
                variant="secondary"
                size="sm"
                label="Discuss"
                evidence={() => flow.conversation}
                command={() => flow.discuss(widget)}
                data-command={`flow.widget.discuss.${widget.id}`}
                data-testid="flow-widget-discuss"
              >
                Discuss
              </CommandButton>
              <Button
                variant="outline"
                size="sm"
                data-command={`flow.widget.refuse.${widget.id}`}
                data-testid="flow-widget-refuse"
                onclick={() => flow.startRefuse(widget)}
              >
                Refuse
              </Button>
            </div>
            {#if flow.refusingId === widget.id}
              <div class="flow-refuse" data-testid="flow-refuse" style="padding: 6px;">
                <textarea
                  class="textarea"
                  data-testid="refuse-widget-reason"
                  placeholder="Optional reason"
                  aria-label="Reason for refusing this change"
                  bind:value={flow.refuseReason}
                ></textarea>
                <div class="row-sm" style="justify-content: flex-end; margin-top: 4px;">
                  <CommandButton
                    variant="destructive"
                    label="Confirm refuse"
                    evidence={() => flow.widgets}
                    command={() => flow.confirmRefuse(widget)}
                    data-command={`flow.widget.refuse.confirm.${widget.id}`}
                    data-testid="confirm-refuse-widget"
                  >
                    Confirm refuse
                  </CommandButton>
                  <Button
                    variant="outline"
                    data-command={`flow.widget.refuse.cancel.${widget.id}`}
                    data-testid="cancel-refuse-widget"
                    onclick={() => flow.cancelRefuse()}
                  >
                    Cancel
                  </Button>
                </div>
              </div>
            {/if}
          {:else}
            <p class="empty">No change widgets yet.</p>
          {/each}
        </div>
      </section>

      <section class="panel" data-testid="flow-files-section">
        <div class="panel__header">
          <h2 class="panel__title">Changed files</h2>
          <span class="muted">{flow.files.length}</span>
        </div>
        <div class="panel__body panel__body--flush">
          {#each flow.files as file (file.path)}
            <Button
              bare
              type="button"
              class="sidebar-item"
              data-testid="flow-file"
              data-path={file.path}
              data-status={file.status}
              data-command={`flow.file.open.${file.path}`}
              onclick={() => openFile(file)}
            >
              <code class="sidebar-item__label">{file.path}</code>
              <span class="badge" data-tone={file.status === "deleted" ? "error" : "accent"}>
                {file.status}
              </span>
              <span class="mono muted">+{file.insertions}/-{file.deletions}</span>
            </Button>
          {:else}
            <p class="empty">No changed files.</p>
          {/each}
        </div>
      </section>

      <section class="panel" data-testid="flow-checkpoints-section">
        <div class="panel__header">
          <h2 class="panel__title">Commits</h2>
          <span class="muted">{flow.checkpoints.length}</span>
        </div>
        <div class="panel__body panel__body--flush">
          {#each flow.checkpoints as entry (entry.id)}
            <Button
              bare
              type="button"
              class="sidebar-item"
              data-testid="flow-checkpoint"
              data-command={`flow.checkpoint.open.${entry.id}`}
              onclick={() => openCheckpoint(entry)}
            >
              <span class="sidebar-item__label">
                <span class="mono muted">{entry.commit}</span>
                {entry.summary}
              </span>
              <span class="badge" data-tone={verificationTone(entry.verification)}>
                {entry.verification}
              </span>
            </Button>
          {:else}
            <p class="empty">No commits.</p>
          {/each}
        </div>
      </section>

      <section class="panel" data-testid="flow-blockers">
        <div class="panel__header">
          <h2 class="panel__title">Blockers</h2>
          <span class="muted">{flow.blockers.filter((blocker) => !blocker.dismissed).length} open</span>
        </div>
        <div class="panel__body panel__body--flush">
          {#each flow.blockers as blocker (blocker.id)}
            <div
              class="flow-blocker sidebar-item"
              id={`flow-blocker-${blocker.id}`}
              tabindex="-1"
              data-testid="flow-blocker"
              data-dismissed={blocker.dismissed ? "true" : "false"}
            >
              <span class="mono muted">{blocker.timestamp}</span>
              <span class="sidebar-item__label">{blocker.text}</span>
              {#if blocker.dismissed}
                <span class="badge" data-tone="success">Dismissed</span>
              {:else}
                <CommandButton
                  variant="outline"
                  size="sm"
                  label="Dismiss"
                  evidence={() => flow.blockers}
                  command={() => flow.dismissBlocker(blocker)}
                  data-command={`flow.blocker.dismiss.${blocker.id}`}
                  data-testid="dismiss-flow-blocker"
                >
                  Dismiss
                </CommandButton>
              {/if}
            </div>
          {:else}
            <p class="empty">No blockers.</p>
          {/each}
        </div>
      </section>

      <section class="panel" data-testid="flow-pr-section">
        <div class="panel__header">
          <h2 class="panel__title">Pull request</h2>
          <div class="row-sm">
            <CommandButton
              variant="secondary"
              label="Retry PR"
              evidence={() => flow.pr}
              command={() => flow.retryPr()}
              data-command="flow.pr.retry"
              data-testid="retry-flow-pr"
              disabled={flow.prError === null}
            >
              Retry PR
            </CommandButton>
            <CommandButton
              variant="secondary"
              label="Mark ready"
              evidence={() => flow.pr?.state}
              command={() => flow.markPrReady()}
              data-command="flow.pr.ready"
              data-testid="mark-flow-pr-ready"
              title={flow.readyDisabled ? "Only a stopped session with a draft PR can be marked ready." : undefined}
              disabled={flow.readyDisabled}
            >
              Mark ready
            </CommandButton>
            <CommandButton
              variant="default"
              label="Merge"
              evidence={() => flow.pr?.state}
              command={() => flow.mergePr()}
              data-command="flow.pr.merge"
              data-testid="merge-flow-pr"
              title={flow.mergeDisabled ? "Only a stopped session with a live PR can be merged." : undefined}
              disabled={flow.mergeDisabled}
            >
              Merge
            </CommandButton>
          </div>
        </div>
        <div class="panel__body">
          {#if flow.pr === null}
            <p class="empty">No pull request yet.</p>
          {:else}
            <p class="row-sm" data-testid="flow-pr" data-state={flow.pr.state}>
              <span class="muted">Forge</span><span>{flow.pr.forge}</span>
              <span class="muted">Number</span><span class="mono">#{flow.pr.number}</span>
              <span class="muted">State</span><span>{flow.pr.state}</span>
              {#if isHttpUrl(flow.pr.url)}
                <a href={flow.pr.url} target="_blank" rel="noopener noreferrer" data-testid="flow-pr-link">
                  {flow.pr.url}
                </a>
              {/if}
            </p>
          {/if}
          {#if flow.prError !== null}
            <p class="message" data-severity="error" data-testid="flow-pr-error" role="alert">
              {flow.prError}
            </p>
          {/if}
          {#if flow.status === "merged" && flow.leftover !== null}
            <p class="muted" data-testid="flow-leftover">{flow.leftover}</p>
          {/if}
        </div>
      </section>

      {#if flow.verification !== null}
        <section class="panel" data-testid="flow-verification" data-status={flow.verification.status}>
          <div class="panel__header">
            <h2 class="panel__title">Verification</h2>
            <span class="badge" data-tone={verificationTone(flow.verification.status)}>
              {flow.verification.status}
            </span>
          </div>
          <div class="panel__body stack-xs">
            <p class="muted" style="margin: 0;" data-testid="flow-verification-source">
              The latest local check the implementation agent ran in the worktree: deterministic
              command output, not an LLM review and not a CI run.
            </p>
            <p class="mono" style="margin: 0;">{flow.verification.command}</p>
            <p class="muted" style="margin: 0;">{flow.verification.timestamp}</p>
            <pre class="verification-output">{outputTail(flow.verification.output)}</pre>
          </div>
        </section>
      {/if}
    </div>
  </div>
</div>
