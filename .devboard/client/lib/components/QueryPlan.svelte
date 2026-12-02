<script lang="ts">
  import { plannedQueries, type PlannedQuery } from "../poll-plan";
  import { PAGE_READ_LIMIT, ReadGate } from "../read-gate";
  import ResourceQuery from "./ResourceQuery.svelte";

  // The whole plan of reads the surfaces on screen show, recomputed whenever
  // the mode, the active tab, a shown run, or the connection changes. One
  // entry per resource: a surface that closes drops its entry, and a
  // resource no surface shows issues no request at all.
  let plan = $state<PlannedQuery[]>([]);
  $effect(() => {
    plan = plannedQueries();
  });

  // One page's reads share one gate, so no plan mounted at once can hold every
  // origin connection in front of the operator's command.
  const pageReads = new ReadGate(PAGE_READ_LIMIT);
</script>

{#each plan as resource (resource.key)}
  <ResourceQuery {resource} {pageReads} />
{/each}
