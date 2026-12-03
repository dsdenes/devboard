<script lang="ts">
  import Button from "./ui/button.svelte";
  import { flow } from "../flow.svelte";
  import { layout } from "../layout.svelte";
  import { verificationTone } from "../status-tone";
  import type { FlowCheckpoint } from "../types";

  interface Props {
    openCheckpoint: (entry: FlowCheckpoint) => void;
  }

  let { openCheckpoint }: Props = $props();

  const GROUP_KEY = "group:commits";
  const expanded = $derived(!layout.flowMenuCollapsed(flow.sessionId, GROUP_KEY));
</script>

<Button
  bare
  class="sidebar-item sidebar-item--group"
  aria-expanded={expanded}
  data-testid="flow-commits-group-header"
  data-command="flow.commits.toggle"
  onclick={() => layout.toggleFlowMenu(flow.sessionId, GROUP_KEY)}
>
  <span class="sidebar-item__toggle" aria-hidden="true">{expanded ? "▾" : "▸"}</span>
  <span class="sidebar-item__label">Commits</span>
  <span class="sidebar-item__meta">{flow.checkpoints.length}</span>
</Button>
{#if expanded}
  <div data-testid="flow-commits-list">
    {#each flow.checkpoints as entry (entry.id)}
      <Button
        bare
        class="sidebar-item"
        style="padding-left: 18px;"
        data-testid="flow-commit-row"
        data-command={`flow.checkpoint.open.${entry.id}`}
        onclick={() => openCheckpoint(entry)}
      >
        <span class="sidebar-item__label">
          <span class="mono muted">{entry.commit}</span>
          {entry.summary}
        </span>
        <span class="badge" data-tone={verificationTone(entry.verification)}>
          {entry.verification}
        </span>
      </Button>
    {:else}
      <p class="sidebar-empty">No commits.</p>
    {/each}
  </div>
{/if}
