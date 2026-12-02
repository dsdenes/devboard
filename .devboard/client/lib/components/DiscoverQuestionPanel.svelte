<script lang="ts">
  import { discover } from "../discover.svelte";
  import { createCommandBusy } from "../command-busy.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Input from "./ui/input.svelte";

  /** The answer form's in-flight state; the snapshot that drops the question confirms it. */
  const answerPending = createCommandBusy({
    label: "Answer",
    evidence: () => discover.question,
    refusal: () => discover.errorRevision,
  });

  // The render only reads the latch; the answering frame settles it here.
  $effect(() => {
    answerPending.settle();
  });
</script>

{#if discover.question !== null}
  <section class="panel discover-question" data-testid="discover-question">
    <div class="panel__header">
      <h2 class="panel__title">The crawl needs a decision</h2>
      <span class="panel__subtitle">Answered once</span>
    </div>
    <div class="panel__body stack-sm">
      <p class="discover-question__message">{discover.question.message}</p>
      {#if discover.question.options.length > 0}
        <div class="choice-list">
          {#each discover.question.options as option (option.label)}
            <CommandButton
              bare
              type="button"
              class="choice"
              label={option.label}
              busyLabel="Answering…"
              evidence={() => discover.question}
              command={() => discover.answer(option.label)}
              data-testid="discover-choice"
              data-command="discover.answer.submit"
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
        class="discover-answer"
        onsubmit={(event) => {
          event.preventDefault();
          if (discover.answerDraft.trim().length === 0) return;
          answerPending.start();
          if (!discover.answer(discover.answerDraft)) answerPending.refuse();
        }}
      >
        <Input
          id="discover-answer-input"
          type="text"
          value={discover.answerDraft}
          oninput={(event) => (discover.answerDraft = event.currentTarget.value)}
          placeholder="Your answer"
          aria-label="Your answer"
          data-testid="discover-answer-input"
        />
        <Button
          variant="default"
          type="submit"
          label="Answer"
          busy={answerPending.busy}
          data-command="discover.answer.submit"
          data-testid="discover-answer"
          disabled={discover.answerDraft.trim().length === 0}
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
