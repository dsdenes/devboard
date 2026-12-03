<script lang="ts">
  import Button from "./ui/button.svelte";
  import { flow } from "../flow.svelte";
  import { layout } from "../layout.svelte";

  interface Props {
    openPullRequest: () => void;
  }

  let { openPullRequest }: Props = $props();

  const GROUP_KEY = "group:pull-request";
  const expanded = $derived(!layout.flowMenuCollapsed(flow.sessionId, GROUP_KEY));
  const row = $derived(
    flow.pr === null ? "Pull request" : `#${flow.pr.number} ${flow.pr.state}`,
  );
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
</Button>
{#if expanded}
  <Button
    bare
    class="sidebar-item"
    style="padding-left: 18px;"
    data-testid="flow-pr-row"
    data-command="open.flow.pull-request"
    onclick={() => openPullRequest()}
  >
    <span class="sidebar-item__label">{row}</span>
  </Button>
{/if}
