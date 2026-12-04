<script lang="ts">
  import { flow } from "./lib/flow.svelte";
  import AgentActivityBar from "./lib/components/AgentActivityBar.svelte";
  import CommandButton from "./lib/components/CommandButton.svelte";
  import FlowQuestion from "./lib/components/FlowQuestion.svelte";
  import FlowSkills from "./lib/components/FlowSkills.svelte";
  import IssuesAgentLog from "./lib/components/IssuesAgentLog.svelte";

  const pendingSteering = $derived(flow.steering.filter((note) => note.status === "new").length);
  const openBlockers = $derived(flow.blockers.filter((blocker) => !blocker.dismissed));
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
    label="Flow overview"
    status={overviewBarState}
    activity={flow.activity}
    startedAt={overviewBarStartedAt}
    waiting={flow.question !== null}
  >
    {#snippet control()}
      <label class="surgical-change">
        <input
          type="checkbox"
          data-testid="flow-surgical-change"
          checked={flow.surgicalChange}
          disabled={flow.surgicalChangeDisabled}
          title={flow.surgicalChangeDisabled
            ? "A surgical change is chosen while the implementation is idle."
            : "Ask the implementation to make the smallest change that satisfies the goal."}
          onchange={(event) =>
            flow.setSurgicalChange((event.currentTarget as HTMLInputElement).checked)}
        />
        <span>surgical change</span>
      </label>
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

  {#if openBlockers.length > 0}
    <section class="panel flow-implementation__blockers" data-testid="flow-blockers">
      <div class="panel__header">
        <h2 class="panel__title">Blockers</h2>
        <span class="muted">{openBlockers.length} open</span>
      </div>
      <div class="panel__body panel__body--flush">
        {#each openBlockers as blocker (blocker.id)}
          <div
            class="flow-blocker sidebar-item"
            id={`flow-blocker-${blocker.id}`}
            tabindex="-1"
            data-testid="flow-blocker"
          >
            <span class="mono muted">{blocker.timestamp}</span>
            <span class="sidebar-item__label">{blocker.text}</span>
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
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <FlowSkills />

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

    {#if flow.question !== null}
      <section class="panel" data-testid="flow-question-section">
        <div class="panel__header">
          <h2 class="panel__title">Implementation question</h2>
        </div>
        <div class="panel__body">
          <FlowQuestion pending={flow.question} target="implementation" testid="flow-question" />
        </div>
      </section>
    {/if}

  </div>
</div>
