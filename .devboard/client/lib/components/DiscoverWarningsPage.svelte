<script lang="ts">
  import { discover } from "../discover.svelte";
  import PageHeader from "./ui/page-header.svelte";
</script>

<div
  class="scroll-column discover-page"
  data-testid="discover-panel"
  data-tab="warnings"
  aria-label="Discover warnings"
>
  <PageHeader
    flat
    titleWrap
    title="Warnings"
    subtitle={`${discover.displayedWarnings.length} ${
      discover.displayedWarnings.length === 1 ? "warning" : "warnings"
    } recorded while validating the published artifacts.`}
    testid="discover-warnings-header"
  />

  <section class="panel">
    <div class="panel__header">
      <h2 class="panel__title">Artifact warnings</h2>
    </div>
    <div class="panel__body panel__body--flush">
      {#if discover.displayedWarnings.length === 0}
        <p class="empty">No warnings. The published artifacts validated cleanly.</p>
      {:else}
        <ol class="discover-warning-list">
          {#each discover.displayedWarnings as warning, index (index)}
            <li class="discover-warning" data-testid="discover-warning">{warning}</li>
          {/each}
        </ol>
      {/if}
    </div>
  </section>
</div>
