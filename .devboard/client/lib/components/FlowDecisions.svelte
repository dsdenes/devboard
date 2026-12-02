<script lang="ts">
  import { flow } from "../flow.svelte";
  import type { FlowDecision } from "../types";
  import CommandButton from "./CommandButton.svelte";
  import Button from "./ui/button.svelte";

  interface Props {
    openDecision: (entry: FlowDecision) => void;
  }

  let { openDecision }: Props = $props();
</script>

<section class="panel" data-testid="flow-decisions-list">
  <div class="panel__header">
    <h2 class="panel__title">Decisions</h2>
    <span class="muted">{flow.decisions.length}</span>
  </div>
  <div class="panel__body panel__body--flush">
    {#each flow.decisions as decision (decision.id)}
      <div
        class="flow-decision"
        data-testid="flow-decision"
        data-decision-id={decision.id}
        data-accepted={decision.accepted ? "true" : "false"}
        data-category={decision.category}
        data-command={`flow.decision.open.${decision.id}`}
      >
        <span class="badge" data-tone="accent" data-category={decision.category}>
          {decision.category}
        </span>
        <Button
          bare
          type="button"
          class="sidebar-item grow"
          data-testid="flow-decision-open"
          data-command={`flow.decision.open.${decision.id}`}
          onclick={() => openDecision(decision)}
        >
          <span class="sidebar-item__label">{decision.concept}</span>
          <span class="muted" style="max-width: 40%; overflow: hidden; text-overflow: ellipsis;">
            {decision.summary}
          </span>
          <span class="mono muted">{decision.files.length} files</span>
        </Button>
        <label class="row-sm" style="gap: 4px;">
          <input
            type="checkbox"
            checked={decision.accepted}
            data-testid="flow-decision-accept"
            data-command={`flow.decision.accept.${decision.id}`}
            onchange={() => flow.toggleDecision(decision)}
          />
          <span class="muted">accepted</span>
        </label>
        <CommandButton
          variant="secondary"
          size="sm"
          label="Discuss"
          evidence={() => flow.conversation}
          command={() => flow.discuss(decision)}
          data-command={`flow.decision.discuss.${decision.id}`}
          data-testid="flow-decision-discuss"
        >
          Discuss
        </CommandButton>
        <Button
          variant="outline"
          size="sm"
          data-command={`flow.decision.refuse.${decision.id}`}
          data-testid="flow-decision-refuse"
          onclick={() => flow.startRefuse(decision)}
        >
          Refuse
        </Button>
      </div>
      {#if flow.refusingId === decision.id}
        <div class="flow-refuse" data-testid="flow-refuse" style="padding: 6px;">
          <textarea
            class="textarea"
            data-testid="refuse-decision-reason"
            placeholder="Optional reason"
            aria-label="Reason for refusing this change"
            bind:value={flow.refuseReason}
          ></textarea>
          <div class="row-sm" style="justify-content: flex-end; margin-top: 4px;">
            <CommandButton
              variant="destructive"
              label="Confirm refuse"
              evidence={() => flow.decisions}
              command={() => flow.confirmRefuse(decision)}
              data-command={`flow.decision.refuse.confirm.${decision.id}`}
              data-testid="confirm-refuse-decision"
            >
              Confirm refuse
            </CommandButton>
            <Button
              variant="outline"
              data-command={`flow.decision.refuse.cancel.${decision.id}`}
              data-testid="cancel-refuse-decision"
              onclick={() => flow.cancelRefuse()}
            >
              Cancel
            </Button>
          </div>
        </div>
      {/if}
    {:else}
      <p class="empty">No decisions yet.</p>
    {/each}
  </div>
</section>
