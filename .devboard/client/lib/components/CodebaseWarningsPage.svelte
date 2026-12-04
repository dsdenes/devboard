<script lang="ts">
  import { codebase } from "../codebase.svelte";
  import PageHeader from "./ui/page-header.svelte";
</script>

<div
  class="scroll-column codebase-page"
  data-testid="codebase-panel"
  data-tab="warnings"
  aria-label="Codebase warnings"
>
  <PageHeader
    flat
    titleWrap
    title="Warnings"
    subtitle={`${codebase.displayedWarnings.length} ${
      codebase.displayedWarnings.length === 1 ? "warning" : "warnings"
    } recorded while validating the published artifacts.`}
    testid="codebase-warnings-header"
  />

  <section class="panel">
    <div class="panel__header">
      <h2 class="panel__title">Artifact warnings</h2>
    </div>
    <div class="panel__body panel__body--flush">
      {#if codebase.displayedWarnings.length === 0}
        <p class="empty">No warnings. The published artifacts validated cleanly.</p>
      {:else}
        <ol class="codebase-warning-list">
          {#each codebase.displayedWarnings as warning, index (index)}
            <li class="codebase-warning" data-testid="codebase-warning">{warning}</li>
          {/each}
        </ol>
      {/if}
    </div>
  </section>
</div>
