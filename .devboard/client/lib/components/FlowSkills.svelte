<script lang="ts">
  import Button from "./ui/button.svelte";
  import { flow } from "../flow.svelte";

  let expanded = $state(false);
  const names = $derived(flow.skills);
</script>

<section class="panel flow-skills" data-testid="flow-skills" data-expanded={expanded}>
  <Button
    bare
    class="sidebar-item flow-skills__toggle"
    aria-expanded={expanded}
    data-testid="flow-skills-toggle"
    data-command="flow.skills.toggle"
    onclick={() => (expanded = !expanded)}
  >
    <span class="sidebar-item__toggle" aria-hidden="true">{expanded ? "▾" : "▸"}</span>
    <span class="sidebar-item__label">Skills ({names.length})</span>
  </Button>
  {#if expanded}
    <div class="panel__body flow-skills__list" data-testid="flow-skills-list">
      {#each names as name (name)}
        <code class="flow-skills__name" data-testid="flow-skill">{name}</code>
      {:else}
        <p class="empty">No skills are discoverable in this repository.</p>
      {/each}
    </div>
  {/if}
</section>
