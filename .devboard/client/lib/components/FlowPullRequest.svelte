<script lang="ts">
  import { flow } from "../flow.svelte";
  import { isHttpUrl } from "../flow-presentation";
  import CommandButton from "./CommandButton.svelte";

  interface Props {
    /** The recorded request this page shows; the top request when unset. */
    number?: number;
  }

  let { number }: Props = $props();

  $effect(() => {
    if (number !== undefined) flow.selectPr(number);
  });

  const pr = $derived(
    number === undefined
      ? (flow.pullRequests.find((row) => row.number === flow.selectedPr) ??
        flow.pullRequests[flow.pullRequests.length - 1] ??
        flow.pr)
      : (flow.pullRequests.find((row) => row.number === number) ?? flow.pr),
  );
  const state = $derived(pr === null ? "none" : pr.state);
</script>

<div class="scroll-column">
  <section class="panel" data-testid="flow-pr-page" data-state={state}>
    <div class="panel__header">
      <h2 class="panel__title">{pr === null ? "Pull request" : `Pull request #${pr.number}`}</h2>
      <div class="row-sm">
        <CommandButton
          variant="secondary"
          label="Retry PR"
          evidence={() => flow.pr}
          command={() => flow.retryPr(number)}
          data-command="flow.pr.retry"
          data-testid="retry-flow-pr"
          disabled={flow.prError === null}
        >
          Retry PR
        </CommandButton>
        <CommandButton
          variant="secondary"
          label="Mark ready"
          evidence={() => pr?.state}
          command={() => flow.markPrReady(pr?.number)}
          data-command="flow.pr.ready"
          data-testid="mark-flow-pr-ready"
          title={pr === null || flow.readyDisabledFor(pr) ? "Only a stopped session with a draft PR can be marked ready." : undefined}
          disabled={pr === null || flow.readyDisabledFor(pr)}
        >
          Mark ready
        </CommandButton>
        <CommandButton
          variant="default"
          label="Merge"
          evidence={() => pr?.state}
          command={() => flow.mergePr(pr?.number)}
          data-command="flow.pr.merge"
          data-testid="merge-flow-pr"
          title={pr === null || flow.mergeDisabledFor(pr) ? "Only a stopped session with a live PR can be merged." : undefined}
          disabled={pr === null || flow.mergeDisabledFor(pr)}
        >
          Merge
        </CommandButton>
      </div>
    </div>
    <div class="panel__body stack-sm">
      {#if pr === null}
        <p class="empty">No pull request yet.</p>
      {:else}
        <p class="row-sm" data-testid="flow-pr" data-state={pr.state}>
          <span class="muted">Forge</span><span>{pr.forge}</span>
          <span class="muted">Number</span><span class="mono">#{pr.number}</span>
          <span class="muted">State</span><span>{pr.state}</span>
          {#if isHttpUrl(pr.url)}
            <a href={pr.url} target="_blank" rel="noopener noreferrer" data-testid="flow-pr-link">
              {pr.url}
            </a>
          {/if}
        </p>
        <p class="row-sm" data-testid="flow-pr-readiness">
          <span class="muted">Mergeability</span><span>{pr.mergeable ?? "unknown"}</span>
          <span class="muted">Checks</span><span>{pr.checks ?? "unknown"}</span>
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
