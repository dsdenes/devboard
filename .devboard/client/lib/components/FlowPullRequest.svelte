<script lang="ts">
  import { flow } from "../flow.svelte";
  import { isHttpUrl } from "../flow-presentation";
  import CommandButton from "./CommandButton.svelte";

  const state = $derived(flow.pr === null ? "none" : flow.pr.state);
</script>

<div class="scroll-column">
  <section class="panel" data-testid="flow-pr-page" data-state={state}>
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
    <div class="panel__body stack-sm">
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
</div>
