<script lang="ts">
  import { connection } from "../connection.svelte";
  import { goal, goalSkills } from "../goal.svelte";
  import { laneLabel, runStartTitle } from "../goal-presentation";
  import { layout } from "../layout.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import AgentActivityBar from "./AgentActivityBar.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import GoalDecisionRecordsPage from "./GoalDecisionRecordsPage.svelte";
  import GoalDocumentPage from "./GoalDocumentPage.svelte";
  import GoalLanePage from "./GoalLanePage.svelte";
  import GoalOverviewPage from "./GoalOverviewPage.svelte";
  import GoalQuestionPanel from "./GoalQuestionPanel.svelte";
  import GoalRecordPage from "./GoalRecordPage.svelte";
  import GoalSkillPage from "./GoalSkillPage.svelte";
  import GoalSkillsPage from "./GoalSkillsPage.svelte";

  interface Props {
    tab: WorkspaceTab | null;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  const lane = $derived(tab?.kind === "lane" ? goal.lane(tab.resourceId) : null);
  const record = $derived(
    tab?.kind === "adr" ? (goal.records.find((entry) => entry.file === tab?.resourceId) ?? null) : null,
  );

  const laneBarState = $derived(
    lane === null
      ? ("idle" as const)
      : lane.status === "running" || lane.status === "retrying"
        ? ("running" as const)
        : lane.status === "failed"
          ? ("failed" as const)
          : ("idle" as const),
  );
  const laneStartedAt = $derived(
    lane === null || laneBarState !== "running" ? null : (goal.laneStartedAt[lane.id] ?? null),
  );
  const recordRunActive = $derived(
    record !== null && goal.running && goal.runFile === record.file,
  );
  const recordBarState = $derived(recordRunActive ? ("running" as const) : ("idle" as const));
  const recordActivity = $derived(recordRunActive ? goal.activity : []);
  const recordQuestion = $derived(recordRunActive ? goal.question : null);

  /** The store fields the presentation module words; the store keeps no copy. */
  const runStartState = $derived({
    creationActive: goal.creationActive,
    revisionActive: goal.revisionActive,
    skillsPrepActive: goalSkills.skillsPrepActive,
    manualRunActive: goal.manualRunActive,
    lifecycleActive: goal.lifecycleActive,
    running: goal.running,
  });

  function openOverview(): void {
    openTab({ id: "overview", kind: "overview", resourceId: "overview", title: "Implementation" });
  }
</script>

<div class="mode-body">
{#if tab?.kind === "lane" && lane !== null}
  <AgentActivityBar
    identity={`${layout.mode}:${tab.id}`}
    label={laneLabel(lane)}
    status={laneBarState}
    activity={lane.activity}
    startedAt={laneStartedAt}
    waiting={lane.question !== null}
  />
{:else if tab?.kind === "adr" && record !== null}
  {#if record.pending}
    <AgentActivityBar
      identity={`${layout.mode}:${tab.id}`}
      label={record.title}
      status={recordBarState}
      activity={recordActivity}
      startedAt={recordRunActive ? goal.runStartedAt : null}
      waiting={recordQuestion !== null}
    >
      {#snippet control()}
        <CommandButton
          variant="default"
          label="Start this record"
          evidence={() => goal.runState}
          refusal={() => connection.refusalRevision("startRun")}
          command={() => goal.startRecord(record)}
          data-command={`goal.adr.start.${record.file}`}
          data-testid="start"
          data-file={record.file}
          title={runStartTitle(runStartState)}
          disabled={goal.runStartDisabled}
        >
          Start this record
        </CommandButton>
      {/snippet}
    </AgentActivityBar>
  {:else}
    <AgentActivityBar
      identity={`${layout.mode}:${tab.id}`}
      label={record.title}
      status={recordBarState}
      activity={recordActivity}
      startedAt={recordRunActive ? goal.runStartedAt : null}
      waiting={recordQuestion !== null}
    />
  {/if}
{/if}

  {#if tab !== null && tab.kind !== "overview" && goal.question !== null}
    <div class="goal-global-question"><GoalQuestionPanel /></div>
  {/if}

  {#if tab === null}
    <div class="goal-page">
      <section class="panel goal-empty-state" data-testid="no-open-page">
        <div class="panel__body stack-sm">
          <h1 class="goal-empty-state__title">No page is open</h1>
          <p class="empty" style="padding: 0;">
            Choose a surface from the sidebar, or return to the lifecycle console.
          </p>
          <div class="row-sm">
            <Button
              variant="default"
              data-command="open.goal.overview"
              onclick={openOverview}
            >
              Open implementation
            </Button>
          </div>
        </div>
      </section>
    </div>
  {:else if tab.kind === "overview"}
    <GoalOverviewPage />
  {:else if tab.kind === "adrs"}
    <GoalDecisionRecordsPage {openTab} />
  {:else if tab.kind === "goal-document"}
    <GoalDocumentPage {openTab} />
  {:else if tab.kind === "skills"}
    <GoalSkillsPage {tab} {openTab} {closeTab} />
  {:else if tab.kind === "skill"}
    <GoalSkillPage {tab} {openTab} {closeTab} />
  {:else if tab.kind === "adr"}
    <GoalRecordPage {tab} {openTab} {closeTab} />
  {:else if tab.kind === "lane"}
    <GoalLanePage {tab} {openTab} {closeTab} />
  {/if}
</div>

<ConfirmDialog
  open={goal.resetArmed}
  title="Reset implementation"
  message="Reset deletes every top-level entry except .devboard, .omp, AGENTS.md, .gitignore, and GOAL.md. The internal .git and .worktree directories are preserved. Any active run, lifecycle, goal creation, revision, or skills preparation stops first."
  confirmLabel="Confirm reset"
  destructive
  testid="reset-confirmation"
  confirmCommand="goal.reset.confirm"
  cancelCommand="goal.reset.cancel"
  evidence={() => goal.resetStatus}
  refusal={() => connection.refusalRevision("resetImplementation")}
  onconfirm={() => goal.confirmReset()}
  oncancel={() => goal.cancelReset()}
/>
