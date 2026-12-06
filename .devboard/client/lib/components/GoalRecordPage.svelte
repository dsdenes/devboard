<script lang="ts">
  import { goal } from "../goal.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import { recordStatusTone } from "../record-status";
  import Button from "./ui/button.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    tab: WorkspaceTab;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  const record = $derived(goal.records.find((entry) => entry.file === tab.resourceId) ?? null);
</script>

{#if record === null}
  <div class="goal-page">
    <section class="panel">
      <div class="panel__body stack-sm">
        <p class="empty" style="padding: 0;">This record is no longer listed.</p>
        <div class="row-sm">
          <Button
            variant="default"
            data-command="goal.adrs.open"
            onclick={() =>
              openTab({ id: "adrs", kind: "adrs", resourceId: "adrs", title: "ADRs" })}
          >
            Back to records
          </Button>
        </div>
      </div>
    </section>
  </div>
{:else}
  <div class="goal-page">
    <PageHeader eyebrow="Decision record" title={record.title} testid="record-header">
      {#snippet meta()}
        {#if goal.next === record.file}
          <span class="badge" data-tone="accent" data-testid="next-marker">Next</span>
        {/if}
        <span
          class="badge"
          data-tone={recordStatusTone(record.status)}
          data-testid="record-status"
        >
          {record.status || "Unknown"}
        </span>
      {/snippet}
      {#snippet actions()}
        <Button
          variant="outline"
          data-command="goal.adrs.open"
          data-testid="back-to-records"
          onclick={() =>
            openTab({ id: "adrs", kind: "adrs", resourceId: "adrs", title: "ADRs" })}
        >
          Back to records
        </Button>
        <Button
          variant="outline"
          data-command={`tab.close.goal.${tab.id}`}
          data-testid="close-record"
          onclick={() => closeTab(tab)}
        >
          Close
        </Button>
      {/snippet}
    </PageHeader>

    <section class="panel" data-testid="record-meta">
      <div class="panel__body">
        <dl class="kv-grid">
          <dt>File</dt>
          <dd><code data-testid="record-file">{record.file}</code></dd>
          <dt>Record status</dt>
          <dd>{record.status || "Unknown"}</dd>
          <dt>Implementation</dt>
          <dd>{record.pending ? "Pending" : "Resolved"}</dd>
        </dl>
      </div>
    </section>

    <section class="panel">
      <div class="panel__header">
        <h2 class="panel__title">Decision summary</h2>
      </div>
      <div class="panel__body">
        <p data-testid="record-summary" style="margin: 0;">
          {record.summary || "No decision summary recorded."}
        </p>
      </div>
    </section>

    {#if record.pending}
      <section class="panel" data-testid="record-action">
        <div class="panel__body">
          <span class="muted">
            Runs one record outside the lifecycle from the activity bar. Stop the lifecycle
            first when it is active.
          </span>
        </div>
      </section>
    {/if}
  </div>
{/if}
