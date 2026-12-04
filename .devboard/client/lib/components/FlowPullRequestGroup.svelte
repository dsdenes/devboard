<script lang="ts">
  import Button from "./ui/button.svelte";
  import { flow } from "../flow.svelte";
  import { layout } from "../layout.svelte";
  import type { FlowPr } from "../types";

  interface Props {
    openPullRequest: (number: number) => void;
  }

  let { openPullRequest }: Props = $props();

  const GROUP_KEY = "group:pull-request";
  const expanded = $derived(!layout.flowMenuCollapsed(flow.sessionId, GROUP_KEY));
  const rows = $derived(flow.pullRequests);

  function tone(pr: FlowPr): "success" | "error" | "warning" {
    if (pr.checks === "passed") return "success";
    if (pr.checks === "failed" || pr.mergeable === "conflicting") return "error";
    return "warning";
  }

  function label(pr: FlowPr): string {
    if (pr.checks === "passed") return "passed";
    if (pr.checks === "failed") return "failed";
    if (pr.checks === "none") return "no checks";
    return "pending";
  }
</script>

<Button
  bare
  class="sidebar-item sidebar-item--group"
  aria-expanded={expanded}
  data-testid="flow-pr-group-header"
  data-command="flow.pr.toggle"
  onclick={() => layout.toggleFlowMenu(flow.sessionId, GROUP_KEY)}
>
  <span class="sidebar-item__toggle" aria-hidden="true">{expanded ? "▾" : "▸"}</span>
  <span class="sidebar-item__label">Pull request</span>
  <span class="sidebar-item__meta">{rows.length}</span>
</Button>
{#if expanded}
  {#each rows as pr (pr.number)}
    <Button
      bare
      class="sidebar-item"
      style="padding-left: 18px;"
      data-testid="flow-pr-row"
      data-number={pr.number}
      data-command={`open.flow.pull-request.${pr.number}`}
      onclick={() => openPullRequest(pr.number)}
    >
      <span class="sidebar-item__label">#{pr.number} {pr.state}</span>
      <span class="badge" data-tone={tone(pr)} data-testid="flow-pr-row-ci">
        {label(pr)}
      </span>
    </Button>
  {:else}
    <Button
      bare
      class="sidebar-item"
      style="padding-left: 18px;"
      data-testid="flow-pr-row"
      data-command="open.flow.pull-request"
      onclick={() => openPullRequest(flow.pr?.number ?? 0)}
    >
      <span class="sidebar-item__label">Pull request</span>
    </Button>
  {/each}
{/if}
