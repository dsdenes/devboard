<script lang="ts">
  import { goal } from "../goal.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import type { AdrRecord } from "../types";
  import AdrTable from "./AdrTable.svelte";
  import Button from "./ui/button.svelte";
  import Input from "./ui/input.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    openTab: (tab: WorkspaceTab) => void;
  }

  let { openTab }: Props = $props();

  type FilterMode = "all" | "pending" | "resolved";
  let filterMode = $state<FilterMode>("all");
  let filterQuery = $state("");

  const resolvedCount = $derived(goal.records.filter((record) => !record.pending).length);
  const pendingCount = $derived(goal.pendingCount);
  const progressLine = $derived(
    `${resolvedCount} of ${goal.records.length} resolved · ${pendingCount} ADR${
      pendingCount === 1 ? "" : "s"
    } pending`,
  );
  const query = $derived(filterQuery.trim().toLowerCase());
  const filteredRecords = $derived(
    goal.records.filter((record) => {
      if (filterMode === "pending" && !record.pending) return false;
      if (filterMode === "resolved" && record.pending) return false;
      if (query.length === 0) return true;
      return [record.title, record.file, record.summary, record.status]
        .join(" ")
        .toLowerCase()
        .includes(query);
    }),
  );

  const filters: Array<{ id: FilterMode; label: string }> = [
    { id: "all", label: "All" },
    { id: "pending", label: "Pending" },
    { id: "resolved", label: "Resolved" },
  ];

  function openAdr(entry: AdrRecord): void {
    openTab({ id: `adr:${entry.file}`, kind: "adr", resourceId: entry.file, title: entry.title });
  }

  function openOverview(): void {
    openTab({ id: "overview", kind: "overview", resourceId: "overview", title: "Implementation" });
  }

  function clearFilters(): void {
    filterMode = "all";
    filterQuery = "";
  }
</script>

<div class="goal-page">
  <PageHeader
    title="Decision records"
    testid="adrs-header"
  >
    {#snippet meta()}
      <span class="muted" data-testid="pending-summary">{progressLine}</span>
    {/snippet}
  </PageHeader>

  {#if goal.records.length === 0}
    <section class="panel" data-testid="adrs-overlay">
      <div class="panel__body stack-sm goal-empty-state">
        <h2 class="goal-empty-state__title">No decision records yet</h2>
        <p class="empty" style="padding: 0;">
          Records appear under <code>adrs/</code> when goal creation or the lifecycle writes them.
        </p>
        <div class="row-sm">
          <Button variant="default" data-command="open.goal.overview" onclick={openOverview}>
            Open implementation
          </Button>
        </div>
      </div>
    </section>
  {:else}
    <section class="panel goal-filters" aria-label="Record filters">
      <div class="panel__body goal-filters__body">
        <Input
          type="search"
          placeholder="Filter by title, file, or summary"
          aria-label="Filter decision records"
          data-testid="adr-search"
          value={filterQuery}
          oninput={(event) => (filterQuery = event.currentTarget.value)}
        />
        <div class="filter-chips" role="group" aria-label="Implementation state">
          {#each filters as entry (entry.id)}
            <Button
              bare
              type="button"
              class="filter-chip"
              aria-pressed={filterMode === entry.id}
              data-testid={`adr-filter-${entry.id}`}
              onclick={() => (filterMode = entry.id)}
            >
              {entry.label}
            </Button>
          {/each}
          {#if filterMode !== "all" || filterQuery.trim().length > 0}
            <Button variant="ghost" size="sm" data-testid="clear-adr-filter" onclick={clearFilters}>
              Clear
            </Button>
          {/if}
        </div>
      </div>
    </section>

    <section class="panel goal-adrs-panel" data-testid="adrs-overlay">
      <AdrTable
        records={filteredRecords}
        onopen={openAdr}
        onstart={(entry) => goal.startRecord(entry)}
      />
    </section>
  {/if}
</div>
