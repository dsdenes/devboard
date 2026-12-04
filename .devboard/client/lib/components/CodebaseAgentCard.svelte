<script lang="ts">
  import { discoverAgent } from "../../../lib/discover-agents.ts";
  import { codebase } from "../codebase.svelte";
  import CommandButton from "./CommandButton.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    agent: string;
  }

  let { agent }: Props = $props();

  const descriptor = $derived(discoverAgent(agent));
  const descriptorLabel = $derived(descriptor?.label ?? agent);
  const card = $derived(codebase.agent(agent));
  const prompt = $derived(codebase.agentPrompt(agent));
  const running = $derived(codebase.active && codebase.activeAgent === agent);
  const question = $derived(codebase.agentQuestionOf(agent));
  const promptError = $derived(prompt?.error ?? null);
  const status = $derived(card?.state ?? "idle");
</script>

{#if descriptor !== null}
  <div
    class="scroll-column codebase-page codebase-agent"
    data-testid="codebase-agent"
    data-agent={agent}
    data-state={status}
    aria-label={descriptorLabel}
  >
    <PageHeader flat titleWrap title={descriptorLabel} testid="codebase-agent-header" />

    {#if card?.error !== null && card?.error !== undefined}
      <p class="message" data-severity="error" data-testid="codebase-agent-error" role="alert">
        {card.error}
      </p>
    {/if}

    {#if question !== null && running}
      <section class="panel codebase-question" data-testid="codebase-agent-question">
        <div class="panel__header">
          <h2 class="panel__title">The agent needs a decision</h2>
          <span class="panel__subtitle">Answered once</span>
        </div>
        <div class="panel__body stack-sm">
          <p class="codebase-question__message">{question.message}</p>
          {#if question.options.length > 0}
            <div class="choice-list">
              {#each question.options as option (option.label)}
                <CommandButton
                  bare
                  class="choice"
                  label={option.label}
                  busyLabel="Answering…"
                  evidence={() => codebase.agentQuestionOf(agent)}
                  command={() => codebase.answer(option.label)}
                  data-testid="codebase-agent-choice"
                >
                  <span class="choice__label">
                    {option.label}
                    {#if option.recommended}
                      <span class="choice__recommended">Recommended</span>
                    {/if}
                  </span>
                </CommandButton>
              {/each}
            </div>
          {/if}
        </div>
      </section>
    {/if}

    <section
      class="panel codebase-agent__prompt"
      data-testid="codebase-agent-prompt"
      aria-label="Agent prompt"
    >
      <div class="panel__header">
        <h2 class="panel__title">Prompt</h2>
        <span class="panel__subtitle">Read-only here</span>
      </div>
      <div class="panel__body stack-sm">
        {#if promptError !== null}
          <p class="message" data-severity="error" data-testid="codebase-agent-prompt-error" role="alert">
            {promptError}
          </p>
        {/if}
        {#if prompt === null}
          <p class="muted">Loading the prompt…</p>
        {:else}
          <pre class="codebase-agent__prompt-text mono" data-testid="codebase-agent-prompt-text" aria-label={`${descriptorLabel} prompt`}>{prompt.text ?? ""}</pre>
        {/if}
      </div>
    </section>
  </div>
{/if}

<style>
  /* The prompt fills the panel body, so the page never leaves that space empty.
     The text scrolls inside this box when it exceeds the available height. */
  .codebase-agent__prompt-text {
    background: var(--background);
    border: 1px solid var(--border);
    border-radius: 3px;
    flex: 1;
    font-size: 11px;
    line-height: 1.45;
    margin: 0;
    min-height: 0;
    overflow: auto;
    padding: 8px;
    white-space: pre;
  }
</style>
