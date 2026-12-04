<script lang="ts">
  import type { GoalEstimate } from "../types";

  interface Props {
    estimate: GoalEstimate | null;
  }

  let { estimate }: Props = $props();
</script>

<section class="panel goal-progress" data-testid="goal-progress">
  <div class="panel__header">
    <h2 class="panel__title">Goal progress</h2>
  </div>
  <div class="panel__body goal-progress__body">
    {#if estimate === null}
      <p class="empty" data-testid="goal-progress-empty">Not estimated yet</p>
    {:else}
      <p class="goal-progress__summary" data-testid="goal-progress-summary">
        {estimate.summary}
      </p>
      <div class="goal-progress__meter">
        <div
          class="goal-progress__track"
          role="progressbar"
          aria-label="Goal completeness"
          aria-valuemin="0"
          aria-valuemax="100"
          aria-valuenow={estimate.percent}
          data-testid="goal-progress-bar"
        >
          <div class="goal-progress__fill" style={`width: ${estimate.percent}%`}></div>
        </div>
        <span class="goal-progress__percent" data-testid="goal-progress-percent">
          {estimate.percent}%
        </span>
      </div>
      <p class="goal-progress__pass" data-testid="goal-progress-pass">
        From epic generation pass {estimate.pass}.
      </p>
    {/if}
  </div>
</section>
