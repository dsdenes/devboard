<script lang="ts">
  import { flow } from "./lib/flow.svelte";
  import FlowGoal from "./FlowGoal.svelte";
  import FlowImplementation from "./FlowImplementation.svelte";
  import FlowReadiness from "./lib/components/FlowReadiness.svelte";
</script>

<div class="flow-overview" data-testid="flow-overview" data-stage={flow.stage}>
  {#if flow.stage === 1}
    <FlowGoal />
  {:else if flow.stage === 2}
    <FlowImplementation />
  {:else}
    <FlowReadiness />
  {/if}
</div>
