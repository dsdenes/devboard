<script lang="ts">
  import { codebase } from "../codebase.svelte";
  import { createCommandBusy } from "../command-busy.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Input from "./ui/input.svelte";

  /** The answer form's in-flight state; the snapshot that drops the question confirms it. */
  const answerPending = createCommandBusy({
    label: "Answer",
    evidence: () => codebase.question,
    refusal: () => codebase.errorRevision,
  });

  // The render only reads the latch; the answering frame settles it here.
  $effect(() => {
    answerPending.settle();
  });
</script>

{#if codebase.question !== null}
  <section class="panel codebase-question" data-testid="codebase-question">
    <div class="panel__header">
      <h2 class="panel__title">The crawl needs a decision</h2>
      <span class="panel__subtitle">Answered once</span>
    </div>
    <div class="panel__body stack-sm">
      <p class="codebase-question__message">{codebase.question.message}</p>
      {#if codebase.question.options.length > 0}
        <div class="choice-list">
          {#each codebase.question.options as option (option.label)}
            <CommandButton
              bare
              type="button"
              class="choice"
              label={option.label}
              busyLabel="Answering…"
              evidence={() => codebase.question}
              command={() => codebase.answer(option.label)}
              data-testid="codebase-choice"
              data-command="codebase.answer.submit"
            >
              <span class="choice__label">
                {option.label}
                {#if option.recommended}
                  <span class="choice__recommended">Recommended</span>
                {/if}
              </span>
              {#if option.description}
                <span class="choice__description">{option.description}</span>
              {/if}
            </CommandButton>
          {/each}
        </div>
      {/if}
      <form
        class="codebase-answer"
        onsubmit={(event) => {
          event.preventDefault();
          if (codebase.answerDraft.trim().length === 0) return;
          answerPending.start();
          if (!codebase.answer(codebase.answerDraft)) answerPending.refuse();
        }}
      >
        <Input
          id="codebase-answer-input"
          type="text"
          value={codebase.answerDraft}
          oninput={(event) => (codebase.answerDraft = event.currentTarget.value)}
          placeholder="Your answer"
          aria-label="Your answer"
          data-testid="codebase-answer-input"
        />
        <Button
          variant="default"
          type="submit"
          label="Answer"
          busy={answerPending.busy}
          data-command="codebase.answer.submit"
          data-testid="codebase-answer"
          disabled={codebase.answerDraft.trim().length === 0}
        >
          Answer
        </Button>
      </form>
      {#if answerPending.notice !== null}
        <CommandNotice
          text={answerPending.notice}
          ondismiss={() => answerPending.dismiss()}
        />
      {/if}
    </div>
  </section>
{/if}
