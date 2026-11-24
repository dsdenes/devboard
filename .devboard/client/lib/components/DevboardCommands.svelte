<script lang="ts">
  import { ompCommands } from "../omp-commands.svelte";
  import PageHeader from "./ui/page-header.svelte";

  const count = $derived(ompCommands.commands.length);
</script>

<div class="mode-body" data-testid="devboard-workspace">
  <PageHeader title="OMP commands" layout="bar" testid="devboard-header">
    {#snippet meta()}
      <span class="devboard-count">
        {count}
        {count === 1 ? "command" : "commands"}
      </span>
    {/snippet}
  </PageHeader>

  <section class="panel devboard-panel" aria-label="OMP commands">
    <div class="devboard-list" data-testid="omp-commands-list">
      {#each ompCommands.commands as command (command.name)}
        <article class="devboard-command" data-testid="omp-command" data-command={command.name}>
          <div class="devboard-command__head">
            <code class="devboard-command__name">/{command.name}</code>
            {#if command.argumentHint.length > 0}
              <code
                class="devboard-command__hint"
                data-testid="omp-command-argument-hint"
                title="Arguments"
              >
                {command.argumentHint}
              </code>
            {/if}
            {#if command.backgroundAgent ||
              command.discover ||
              command.flow ||
              command.goal ||
              command.managed}
              <div class="devboard-command__labels">
                {#if command.backgroundAgent}
                  <span
                    class="devboard-command__label"
                    data-testid="omp-command-background-agent"
                    title="Consumed by a background agent"
                  >
                    Background agent
                  </span>
                {/if}
                {#if command.discover}
                  <span
                    class="devboard-command__label"
                    data-testid="omp-command-discover"
                    title="Part of the Discover functionality"
                  >
                    Discover
                  </span>
                {/if}
                {#if command.flow}
                  <span
                    class="devboard-command__label"
                    data-testid="omp-command-flow"
                    title="Consumed by Flow mode"
                  >
                    Flow
                  </span>
                {/if}
                {#if command.goal}
                  <span
                    class="devboard-command__label"
                    data-testid="omp-command-goal"
                    title="Consumed by Goal mode"
                  >
                    Goal
                  </span>
                {/if}
                {#if command.managed}
                  <span
                    class="devboard-command__label"
                    data-testid="omp-command-managed"
                    title="Shipped with Devboard"
                  >
                    Managed
                  </span>
                {/if}
              </div>
            {/if}
          </div>
          {#if command.description.length > 0}
            <p class="devboard-command__description">{command.description}</p>
          {/if}
        </article>
      {:else}
        <p class="empty" data-testid="omp-commands-empty">
          {ompCommands.loaded
            ? "No OMP commands are installed in .omp/commands."
            : "Loading the OMP command catalog…"}
        </p>
      {/each}
    </div>
  </section>
</div>

<style>
  .devboard-count {
    color: var(--muted-foreground);
    font-family: var(--font-mono);
    font-size: 11px;
  }

  .devboard-panel {
    flex: 1;
    min-height: 0;
  }

  .devboard-list {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 4px 0;
  }

  .devboard-command {
    border-bottom: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 12px;
  }

  .devboard-command:last-child {
    border-bottom: 0;
  }

  .devboard-command__head {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
    row-gap: 4px;
  }

  .devboard-command__labels {
    display: flex;
    flex: 0 0 auto;
    flex-wrap: wrap;
    gap: 4px;
    margin-left: auto;
  }

  .devboard-command__name {
    color: var(--foreground);
    flex: 0 0 auto;
    font-family: var(--font-mono);
    font-size: 12px;
    font-weight: 600;
  }

  .devboard-command__hint {
    color: var(--muted-foreground);
    flex: 0 1 auto;
    font-family: var(--font-mono);
    font-size: 11px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .devboard-command__label {
    border: 1px solid var(--border-strong);
    border-radius: 999px;
    color: var(--muted-foreground);
    flex: 0 0 auto;
    font-family: var(--font-sans);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.08em;
    line-height: 1.2;
    padding: 2px 6px;
    text-transform: uppercase;
  }

  .devboard-command__description {
    color: var(--muted-foreground);
    font-size: 12px;
    line-height: 1.45;
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
