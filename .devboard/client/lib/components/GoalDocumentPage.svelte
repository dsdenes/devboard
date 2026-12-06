<script lang="ts">
  import { connection } from "../connection.svelte";
  import { goal, goalSkills } from "../goal.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    openTab: (tab: WorkspaceTab) => void;
  }

  let { openTab }: Props = $props();

  function openSkills(): void {
    openTab({ id: "skills", kind: "skills", resourceId: "skills", title: "Skills" });
  }

  const createGoalTitle = $derived(
    goal.creationActive
      ? "Restart goal creation."
      : goal.goalReady
        ? "Start a new goal creation and replace the current goal."
        : goal.running || goal.lifecycleActive || goal.revisionActive
          ? "Stop the active run and start goal creation."
          : "Start goal creation.",
  );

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

  const documentState = $derived(goal.goalReady ? "Read-only" : "Not written yet");
</script>

<div class="goal-page goal-page--fill">
  <PageHeader title="Goal document" subtitle={documentState} testid="document-header">
    {#snippet meta()}
      {#if operationText !== null}
        <span class="badge" data-tone="accent">{operationText}</span>
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if goalSkills.preparedSkills.length > 0}
        <Button
          variant="outline"
          data-command="goal.skills.open"
          data-testid="show-skills"
          onclick={openSkills}
        >
          Show skills ({goalSkills.preparedSkills.length})
        </Button>
      {:else}
        <CommandButton
          variant="outline"
          label="Prepare skills"
          evidence={() => goalSkills.skillsPrepActive}
          refusal={() => connection.refusalRevision("prepareSkills")}
          command={() => goalSkills.prepare()}
          data-command="goal.skills.prepare"
          data-testid="prepare-skills"
          disabled={goalSkills.prepareDisabled}
        >
          Prepare skills
        </CommandButton>
      {/if}
      <CommandButton
        variant="secondary"
        label={goal.goalReady ? "Recreate goal" : "Create goal"}
        evidence={() => goal.creationActive}
        refusal={() => connection.refusalRevision("createGoal")}
        command={() => goal.createGoal()}
        data-command="goal.create"
        data-testid="create-goal"
        title={createGoalTitle}
        disabled={!connection.open}
      >
        {goal.goalReady ? "Recreate goal" : "Create goal"}
      </CommandButton>
    {/snippet}
  </PageHeader>

  <section class="panel goal-document" data-testid="goal-editor">
    <div class="panel__body goal-details">
      <pre class="goal-document__text mono" data-testid="goal-text" aria-label="Goal document">{goal.goalText}</pre>
    </div>
    <div class="panel__footer goal-revision">
      <div class="goal-revision__heading">
        <input
          class="goal-revision__input"
          type="text"
          bind:value={goal.revisionRequest}
          placeholder="Guidance for the revision (optional)"
          aria-label="Revision guidance"
          data-testid="revision-request"
        />
        <CommandButton
          variant="secondary"
          label="Revise goal"
          evidence={() => goal.revisionActive}
          refusal={() => connection.refusalRevision("reviseGoal")}
          command={() => goal.reviseGoal()}
          data-command="goal.revise"
          data-testid="revise-goal"
          disabled={goal.revisionDisabled}
        >
          Revise goal
        </CommandButton>
      </div>
      <p class="goal-revision__hint">
        Revision rewrites the document through the revision agent. Guidance steers it; an empty
        field leaves the rewrite to the agent.
      </p>
    </div>
  </section>
</div>
