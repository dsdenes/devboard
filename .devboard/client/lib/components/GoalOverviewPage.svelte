<script lang="ts">
  import { createCommandBusy } from "../command-busy.svelte";
  import { connection } from "../connection.svelte";
  import { goal, goalSkills } from "../goal.svelte";
  import { lifecycleButtonTitle, runStartTitle } from "../goal-presentation";
  import CommandButton from "./CommandButton.svelte";
  import GoalProgress from "./GoalProgress.svelte";
  import GoalQuestionPanel from "./GoalQuestionPanel.svelte";
  import Button from "./ui/button.svelte";
  import Input from "./ui/input.svelte";
  import PageHeader from "./ui/page-header.svelte";

  const maxLanesPending = createCommandBusy({
    label: "Save",
    evidence: () => goal.maxLanesRevision,
    refusal: () => connection.refusalRevision("setGoalMaxLanes"),
  });

  $effect(() => {
    maxLanesPending.settle();
  });

  // The saved maximum seeds the field; a repeated poll of the same value never
  // erases what the operator is typing.
  let maxLanesDraft = $state("4");
  let seededMaxLanes = $state(4);
  $effect(() => {
    if (seededMaxLanes === goal.maxLanes) return;
    seededMaxLanes = goal.maxLanes;
    maxLanesDraft = String(goal.maxLanes);
  });

  function saveMaxLanes(): void {
    if (!goal.saveMaxLanes(maxLanesDraft)) maxLanesPending.refuse();
  }

  const pendingCount = $derived(goal.pendingCount);

  const operationText = $derived(
    goal.creationActive
      ? "Creating the goal"
      : goal.revisionActive
        ? "Revising the goal"
        : goalSkills.skillsPrepActive
          ? "Preparing skills"
          : goal.running
            ? `Manual run: ${goal.runTitle ?? "ADR"}`
            : null,
  );

  const runStartState = $derived({
    creationActive: goal.creationActive,
    revisionActive: goal.revisionActive,
    skillsPrepActive: goalSkills.skillsPrepActive,
    manualRunActive: goal.manualRunActive,
    lifecycleActive: goal.lifecycleActive,
    running: goal.running,
  });
  const lifecycleButtonState = $derived({
    lifecycleActive: goal.lifecycleActive,
    goalReady: goal.goalReady,
    skillsPrepared: goalSkills.skillsPrepared,
  });
</script>

<div class="goal-page goal-page--console" data-testid="goal-overview">
  <PageHeader
    layout="bar"
    title="Implementation"
    subtitle="Drive the lifecycle, or resolve a single decision record by hand."
    testid="implementation-header"
  >
    {#snippet meta()}
      <span class="muted" data-testid="pending-summary">
        {pendingCount} ADR{pendingCount === 1 ? "" : "s"} pending
      </span>
    {/snippet}
    {#snippet actions()}
      {#if goal.lifecycleActive}
        <CommandButton
          variant="secondary"
          label={goal.lifecycle.paused ? "Resume" : "Pause"}
          evidence={() => goal.lifecycle.paused}
          refusal={() => connection.refusalRevision("pauseLifecycle", "resumeLifecycle")}
          command={() =>
            goal.lifecycle.paused ? goal.resumeLifecycle() : goal.pauseLifecycle()}
          data-command={goal.lifecycle.paused ? "goal.lifecycle.resume" : "goal.lifecycle.pause"}
        >
          {goal.lifecycle.paused ? "Resume" : "Pause"}
        </CommandButton>
      {/if}
      <CommandButton
        variant="outline"
        label="Resolve next ADR"
        evidence={() => goal.runState}
        refusal={() => connection.refusalRevision("startRun")}
        command={() => goal.startNext()}
        data-command="goal.adr.start-next"
        data-testid="start-next"
        title={runStartTitle(runStartState)}
        disabled={goal.runStartDisabled || goal.next === null}
      >
        Resolve next ADR
      </CommandButton>
      <Button
        variant="outline"
        data-command="goal.reset"
        data-testid="reset-implementation"
        disabled={goal.resetDisabled}
        onclick={() => goal.armReset()}
      >
        Reset implementation
      </Button>
      <CommandButton
        variant={goal.lifecycleActive ? "destructive" : "default"}
        label={goal.lifecycleActive ? "Stop implementation" : "Start implementation"}
        evidence={() => goal.lifecycleActive}
        refusal={() => connection.refusalRevision("startLifecycle", "stopLifecycle")}
        command={() => goal.toggleLifecycle()}
        data-command="goal.lifecycle.toggle"
        data-testid="lifecycle-control"
        title={lifecycleButtonTitle(lifecycleButtonState)}
        disabled={goal.lifecycleButtonDisabled}
      >
        {goal.lifecycleActive ? "Stop implementation" : "Start implementation"}
      </CommandButton>
    {/snippet}
    {#snippet footer()}
      <div class="goal-lanes" data-testid="lane-limit">
        <div class="goal-lanes__field">
          <div class="goal-lanes__control">
            <label class="goal-lanes__label" for="goal-max-lanes">Max lanes</label>
            <Input
              id="goal-max-lanes"
              type="text"
              inputmode="numeric"
              aria-label="Max lanes: maximum concurrently running implementation lanes"
              data-testid="max-lanes-input"
              value={maxLanesDraft}
              style="width: 64px; text-align: center;"
              oninput={(event) => (maxLanesDraft = event.currentTarget.value)}
            />
            <CommandButton
              variant="secondary"
              label="Save"
              busyLabel="Saving…"
              evidence={() => goal.maxLanesRevision}
              refusal={() => connection.refusalRevision("setGoalMaxLanes")}
              command={saveMaxLanes}
              data-command="goal.lanes.save"
              data-testid="max-lanes-save"
              disabled={!connection.open}
            >
              Save
            </CommandButton>
          </div>
          {#if goal.maxLanesError !== null}
            <p
              class="message"
              data-severity="error"
              role="alert"
              data-testid="max-lanes-error"
            >
              {goal.maxLanesError}
            </p>
          {/if}
        </div>
        <p class="goal-lanes__saved" data-testid="max-lanes-saved">
          Saved: <span class="mono">{goal.maxLanes}</span> lane{goal.maxLanes === 1 ? "" : "s"}
        </p>
        <p class="goal-lanes__hint">
          Lowering the limit never stops a running lane; a waiting epic starts once the running
          count drops below it.
        </p>
      </div>
    {/snippet}
  </PageHeader>

  {#if connection.lastError !== null || connection.upgradePending || operationText !== null || goal.runState === "stopped"}
    <div class="goal-notices" data-testid="goal-notices">
      {#if connection.lastError !== null}
        <p class="message" data-severity="error" role="alert">{connection.lastError}</p>
      {/if}
      {#if goal.creationActive}
        <p class="message" data-testid="goal-creation-active" data-severity="notice" role="status">
          Creating the goal. The document is being written by the agent.
        </p>
      {/if}
      {#if goal.revisionActive}
        <p class="message" data-testid="goal-revision-active" data-severity="notice" role="status">
          Revising the goal with your guidance.
        </p>
      {/if}
      {#if goalSkills.skillsPrepActive}
        <p class="message" data-testid="skills-preparation-active" data-severity="notice" role="status">
          Preparing skills from the goal.
        </p>
      {/if}
      {#if goal.runState === "stopped" && !goal.lifecycleActive}
        <p class="message" data-testid="run-stopped" data-severity="notice" role="status">
          Run stopped. The last action is kept below.
        </p>
      {/if}
      {#if connection.upgradePending}
        <p class="message" data-testid="upgrade-pending" data-severity="notice" role="status">
          An update is waiting for the current work to finish. This dashboard restarts when it
          ends.
        </p>
      {/if}
    </div>
  {/if}

  {#if goal.resetting || goal.resetStatus !== null}
    <p
      class="message"
      data-severity="warning"
      data-testid={goal.resetting ? "reset-running" : "reset-status"}
      role="status"
    >
      {goal.resetting ? "Resetting implementation…" : goal.resetStatus}
    </p>
  {/if}

  <GoalQuestionPanel />

  <GoalProgress estimate={goal.estimate} />
</div>
