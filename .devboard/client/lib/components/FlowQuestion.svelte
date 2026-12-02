<script lang="ts">
  import { createCommandBusy } from "../command-busy.svelte";
  import { flow } from "../flow.svelte";
  import type { AnswerTarget, RunQuestion } from "../types";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Button from "./ui/button.svelte";

  interface Props {
    pending: RunQuestion;
    target: AnswerTarget;
    testid: string;
  }

  let { pending, target, testid }: Props = $props();

  const answerPending = createCommandBusy({
    label: "Submit answer",
    evidence: () => flow.answerActivity(target),
  });

  // The render only reads the latch; the answering frame settles it here.
  $effect(() => {
    answerPending.settle();
  });
</script>

<div class="flow-question" data-testid={testid} data-target={target}>
  <p class="flow-question__message">{pending.message}</p>
  {#if pending.options.length > 0}
    <div class="choice-list">
      {#each pending.options as option (option.label)}
        <CommandButton
          bare
          type="button"
          class="choice"
          label={option.label}
          busyLabel="Answering…"
          evidence={() => flow.answerActivity(target)}
          command={() => flow.answerQuestion(pending, option.label, target)}
          data-testid="flow-choice"
          data-command={`flow.answer.submit.${target}`}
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
    class="answer-form"
    onsubmit={(event) => {
      event.preventDefault();
      if (flow.answers[target].trim().length === 0) return;
      answerPending.start();
      if (!flow.answerQuestion(pending, flow.answers[target], target)) {
        answerPending.refuse();
      }
    }}
  >
    <input
      id={`flow-answer-${target}`}
      class="textarea"
      style="min-height: 28px; padding: 4px 6px;"
      type="text"
      value={flow.answers[target]}
      oninput={(event) => (flow.answers[target] = event.currentTarget.value)}
      placeholder="Your answer"
      aria-label="Your answer"
      data-testid="flow-answer-input"
    />
    <Button
      variant="default"
      type="submit"
      label="Submit answer"
      busy={answerPending.busy}
      data-command={`flow.answer.submit.${target}`}
      data-testid="flow-submit-answer"
      disabled={flow.answers[target].trim().length === 0}
    >
      Submit answer
    </Button>
  </form>
  {#if answerPending.notice !== null}
    <CommandNotice text={answerPending.notice} ondismiss={() => answerPending.dismiss()} />
  {/if}
</div>
