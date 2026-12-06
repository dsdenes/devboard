<script lang="ts">
  import { createCommandBusy } from "../command-busy.svelte";
  import { connection } from "../connection.svelte";
  import { goal } from "../goal.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";

  const answerPending = createCommandBusy({
    label: "Submit answer",
    // The answering frame confirms it: the `questionCleared` broadcast of an
    // accepted answer, or the refusal of the `answer` command itself.
    evidence: () => goal.answerRevision,
    refusal: () => connection.refusalRevision("answer"),
  });

  // The render only reads the latches; the answering frame settles them here.
  $effect(() => {
    answerPending.settle();
  });

  /** Dispatches one answer; a dispatch that sent nothing releases its label. */
  function submitAnswer(value: string): boolean {
    const sent = goal.submitAnswer(value);
    if (!sent) answerPending.refuse();
    return sent;
  }
</script>

{#if goal.question !== null}
  {@const pending = goal.question}
  <section class="panel goal-question" data-testid="question">
    <div class="panel__header">
      <h2 class="panel__title">Waiting on you</h2>
      <span class="badge" data-tone="accent">run blocked</span>
    </div>
    <div class="panel__body stack-sm">
      <p class="muted" style="margin: 0;">{pending.message}</p>
      {#if pending.options.length > 0}
        <div class="choice-list">
          {#each pending.options as option (option.label)}
            <CommandButton
              bare
              type="button"
              class="choice"
              label={option.label}
              busyLabel="Answering…"
              evidence={() => goal.answerRevision}
              refusal={() => connection.refusalRevision("answer")}
              command={() => submitAnswer(option.label)}
              data-testid="choice"
              data-command="goal.answer.submit"
            >
              <span class="choice__label">
                {option.label}
                {#if option.recommended}
                  <span class="choice__recommended" data-testid="recommended">Recommended</span>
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
        class="answer-form"
        onsubmit={(event) => {
          event.preventDefault();
          if (goal.draft.trim().length === 0) return;
          answerPending.start();
          submitAnswer(goal.draft);
        }}
      >
        <input
          id="goal-answer-input"
          class="goal-answer-input"
          style="min-height: 28px; padding: 4px 8px;"
          type="text"
          bind:value={goal.draft}
          placeholder="Your answer"
          aria-label="Your answer"
          data-testid="answer-input"
        />
        <Button
          variant="default"
          type="submit"
          label="Submit answer"
          busy={answerPending.busy}
          data-command="goal.answer.submit"
          data-testid="submit-answer"
          disabled={goal.draft.trim().length === 0}
        >
          Submit answer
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
