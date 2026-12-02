<script lang="ts">
  import { QueryClientProvider } from "@tanstack/svelte-query";
  import { queryClient } from "../query-client";
  import type { PlannedQuery } from "../poll-plan";
  import { PAGE_READ_LIMIT, ReadGate } from "../read-gate";
  import ResourceQuery from "./ResourceQuery.svelte";

  // Two surfaces showing one resource: both mount the same key, which must
  // cost one request. One page shares one gate across its mounted reads.
  const resource: PlannedQuery = {
    key: "getIssues:/issues",
    command: { type: "getIssues" },
    interval: 10_000,
    enabled: true,
    once: false,
  };
  const pageReads = new ReadGate(PAGE_READ_LIMIT);
</script>

<QueryClientProvider client={queryClient}>
  <ResourceQuery {resource} {pageReads} />
  <ResourceQuery {resource} {pageReads} />
</QueryClientProvider>
