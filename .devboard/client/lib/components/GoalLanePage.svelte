<script lang="ts">
  import { createCommandBusy } from "../command-busy.svelte";
  import { connection } from "../connection.svelte";
  import { goal } from "../goal.svelte";
  import { laneIdentity, laneLabel } from "../goal-presentation";
  import type { WorkspaceTab } from "../layout.svelte";
  import type { Lane } from "../types";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    tab: WorkspaceTab;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  function openOverview(): void {
    openTab({ id: "overview", kind: "overview", resourceId: "overview", title: "Implementation" });
  }

  const lane = $derived(goal.lane(tab.resourceId));

  const laneAnswerPending = createCommandBusy({
    label: "Submit answer",
    evidence: () => goal.answerRevision,
    refusal: () => connection.refusalRevision("answer"),
  });

  $effect(() => {
    laneAnswerPending.settle();
  });

  function lanePanel(entry: Lane) {
    const activity = entry.activity;
    return {
      current: activity.length > 0 ? [activity[activity.length - 1] ?? ""] : [],
      history: activity.slice(0, -1),
      identity: laneIdentity(entry),
      label: laneLabel(entry),
    };
  }
</script>

{#if lane === null}
  <div class="goal-page">
    <section class="panel">
      <div class="panel__body stack-sm">
        <p class="empty" style="padding: 0;">This lane is no longer active.</p>
        <div class="row-sm">
          <Button variant="default" data-command="open.goal.overview" onclick={openOverview}>
            Back to implementation
          </Button>
        </div>
      </div>
    </section>
  </div>
{:else}
  {@const panel = lanePanel(lane)}
  <div class="goal-page">
    <PageHeader eyebrow="Lane" title={panel.label} testid="lane-header">
      {#snippet meta()}
        <span class="muted">Attempt <span class="mono">{lane.attempt}</span></span>
      {/snippet}
      {#snippet actions()}
        <Button
          variant="outline"
          data-command={`tab.close.goal.${tab.id}`}
          data-testid="close-lane"
          onclick={() => closeTab(tab)}
        >
          Close
        </Button>
      {/snippet}
    </PageHeader>

    <section id="lane-panel" class="panel" data-testid="lane-panel" data-lane={lane.id}>
      <div class="panel__header">
        <p class="panel__title" data-testid="lane-identity">
          {#if panel.identity.text.length > 0}
            {panel.identity.text}{#if panel.identity.url !== null}{" — "}{/if}
          {/if}
          {#if panel.identity.url !== null}
            <a
              href={panel.identity.url}
              target="_blank"
              rel="noopener noreferrer"
              data-testid="lane-identity-link">{panel.identity.url}</a>
          {/if}
        </p>
      </div>
      <div class="panel__body">
        <dl class="kv-grid">
          <dt>Kind</dt>
          <dd>
            {lane.kind === "generation"
              ? "Epic generation"
              : lane.kind === "adr"
                ? "Record resolution"
                : "Epic implementation"}
          </dd>
          <dt>Record</dt>
          <dd>
            {#if lane.record === null}
              <span class="muted">—</span>
            {:else}
              <code>{lane.record.file}</code>
            {/if}
          </dd>
          <dt>Epic</dt>
          <dd>
            {#if lane.epic === null}
              <span class="muted">—</span>
            {:else}
              #{lane.epic.number} {lane.epic.title}
            {/if}
          </dd>
        </dl>
      </div>
    </section>

    {#if lane.question !== null}
      {@const pending = lane.question}
      <section class="panel goal-question" data-testid="lane-question" data-lane={lane.id}>
        <div class="panel__header">
          <h2 class="panel__title">Waiting on you</h2>
          <span class="badge" data-tone="accent">lane blocked</span>
        </div>
        <div class="panel__body stack-sm">
          <p class="muted" style="margin: 0;">{pending.message}</p>
          {#if pending.options.length > 0}
            <div class="choice-list">
              {#each pending.options as option (option.label)}
                <CommandButton
                  bare
                  type="button"
                  class="choice"
                  label={option.label}
                  busyLabel="Answering…"
                  evidence={() => goal.answerRevision}
                  refusal={() => connection.refusalRevision("answer")}
                  command={() => goal.submitLaneAnswer(lane.id, option.label)}
                  data-testid="lane-choice"
                  data-command={`goal.lane.answer.submit.${lane.id}`}
                >
                  <span class="choice__label">
                    {option.label}
                    {#if option.recommended}
                      <span class="choice__recommended">Recommended</span>
                    {/if}
                  </span>
                  {#if option.description}
                    <span class="choice__description">{option.description}</span>
                  {/if}
                </CommandButton>
              {/each}
            </div>
          {/if}
          <form
            class="answer-form"
            onsubmit={(event) => {
              event.preventDefault();
              if (goal.laneDraftFor(lane.id).trim().length === 0) return;
              laneAnswerPending.start();
              if (!goal.submitLaneAnswer(lane.id, goal.laneDraftFor(lane.id))) {
                laneAnswerPending.refuse();
              }
            }}
          >
            <input
              id={`lane-answer-${lane.id}`}
              class="goal-answer-input"
              style="min-height: 28px; padding: 4px 8px;"
              type="text"
              value={goal.laneDraftFor(lane.id)}
              oninput={(event) => goal.setLaneDraft(lane.id, event.currentTarget.value)}
              placeholder="Your answer"
              aria-label="Your answer"
              data-testid="lane-answer-input"
            />
            <Button
              variant="default"
              type="submit"
              label="Submit answer"
              busy={laneAnswerPending.busy}
              data-command={`goal.lane.answer.submit.${lane.id}`}
              data-testid="lane-submit-answer"
              disabled={goal.laneDraftFor(lane.id).trim().length === 0}
            >
              Submit answer
            </Button>
          </form>
          {#if laneAnswerPending.notice !== null}
            <CommandNotice
              text={laneAnswerPending.notice}
              ondismiss={() => laneAnswerPending.dismiss()}
            />
          {/if}
        </div>
      </section>
    {/if}
  </div>
{/if}
