<script lang="ts">
  import { flow } from "./lib/flow.svelte";
  import FlowQuestion from "./lib/components/FlowQuestion.svelte";
  import IssuesAgentLog from "./lib/components/IssuesAgentLog.svelte";
  import Button from "./lib/components/ui/button.svelte";

  const hasGoal = $derived(flow.goal.trim().length > 0);
  const goalHeaderState = $derived.by(() => {
    if (flow.restoring) {
      return { state: "restoring", tone: "accent", label: "Restoring" };
    }
    if (flow.goalCreation !== null) {
      return { state: "running", tone: "accent", label: "Interview running" };
    }
    if (hasGoal) {
      return { state: "saved", tone: "success", label: "Saved" };
    }
    return { state: "empty", tone: null, label: "No goal yet" };
  });
</script>

<div class="scroll-column flow-goal-page" data-testid="flow-goal-page">
  <section
    class="panel flow-goal-panel"
    class:flow-goal-panel--collapsed={flow.goalCreation !== null}
    class:flow-goal-panel--empty={flow.goalCreation === null && !hasGoal}
    data-testid="flow-goal"
    data-collapsed={flow.goalCreation === null ? "false" : "true"}
  >
    <div class="panel__header flow-goal__header">
      <div class="flow-goal__identity">
        <h2 class="panel__title flow-goal__title">Flow goal</h2>
        <span
          class="badge flow-goal__state"
          data-state={goalHeaderState.state}
          data-tone={goalHeaderState.tone}
          data-testid="flow-goal-state"
        >
          {goalHeaderState.label}
        </span>
      </div>
      <div class="row-sm flow-goal__actions">
        <Button
          variant={hasGoal ? "outline" : "default"}
          data-command="flow.goal.create"
          data-testid="elaborate-flow-goal"
          title={flow.restoring ? "A stored Flow session is still being restored." : undefined}
          disabled={flow.restoring}
          onclick={() => flow.createGoal()}
        >
          {hasGoal ? "Elaborate a new flow goal" : "Elaborate flow goal"}
        </Button>
      </div>
    </div>
    {#if flow.goalCreation === null}
      {#if hasGoal}
        <div class="panel__body flow-goal-editor">
          <pre class="flow-document__text mono" data-testid="flow-goal-text" aria-label="Flow goal">{flow.goal}</pre>
        </div>
      {:else if flow.restoring}
        <div class="panel__body flow-goal-onboarding" data-testid="flow-restoring">
          <p style="margin: 0;">
            This dashboard holds a Flow session that is still being restored. Its goal, decision board,
            and decisions appear as soon as the restore finishes.
          </p>
        </div>
      {:else}
        <div class="panel__body flow-goal-onboarding" data-testid="flow-goal-onboarding">
          <p style="margin: 0;">
            The Flow goal starts as an <strong>interview</strong>: the agent asks one question at a
            time until the end result and its boundaries are settled. It writes one
            <strong>goal</strong>. The <strong>implementation</strong> agent then works from that
            goal in an isolated worktree.
          </p>
          <p class="muted" style="margin: 0;">
            Describe the goal in your own words below; Elaborate flow goal starts the interview.
          </p>
        </div>
      {/if}
      {#if !flow.restoring}
        <div class="panel__body">
          <div class="field">
            <label class="field__label" for="flow-goal-brief">Initial goal and request</label>
            <textarea
              id="flow-goal-brief"
              class="textarea"
              data-testid="flow-goal-brief"
              rows="4"
              placeholder="Describe the goal you want to reach and the request that starts it."
              bind:value={flow.goalBrief}
            ></textarea>
          </div>
          <p class="muted" style="margin: 6px 0 0;">
            The interview starts from these words and asks for anything they leave open.
          </p>
        </div>
      {/if}
    {/if}
  </section>

  {#if flow.goalCreation !== null}
    {@const creation = flow.goalCreation}
    <section class="panel" data-testid="flow-goal-active">
      <div class="panel__header">
        <h2 class="panel__title">Goal interview</h2>
        <Button
          variant="outline"
          data-command="flow.goal.cancel"
          data-testid="cancel-flow-goal"
          onclick={() => flow.cancelGoal()}
        >
          Cancel goal interview
        </Button>
      </div>
      <div class="panel__body stack-sm">
        {#if creation.error}
          <div class="flow-error" data-testid="flow-goal-resume-error">
            <p style="margin: 0 0 6px;">{creation.error}</p>
            <Button
              variant="secondary"
              data-command="flow.goal.retry"
              data-testid="retry-flow-goal"
              onclick={() => flow.retryGoalResume()}
            >
              Retry resume
            </Button>
          </div>
        {/if}
        {#if creation.question !== null}
          <FlowQuestion
            pending={creation.question}
            target="goal"
            testid="flow-goal-question"
          />
        {/if}
        <div class="flow-goal-activity" data-testid="flow-goal-activity-section">
          <div class="field__label">Interview activity</div>
          <IssuesAgentLog
            lines={creation.activity}
            testid="flow-goal-activity"
            identity={flow.goalCreationStartedAt ?? ""}
          />
        </div>
      </div>
    </section>
  {/if}
</div>
