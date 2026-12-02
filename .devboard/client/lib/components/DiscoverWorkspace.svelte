<script lang="ts">
  import { DISCOVER_AGENTS } from "../../../lib/discover-agents.ts";
  import { discover } from "../discover.svelte";
  import { layout } from "../layout.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import { discoverRunSummary, discoverSuiteRunState } from "../run-state";
  import AgentActivityBar from "./AgentActivityBar.svelte";
  import DiscoverAgentCard from "./DiscoverAgentCard.svelte";
  import DiscoverGlossaryPage from "./DiscoverGlossaryPage.svelte";
  import DiscoverOverview from "./DiscoverOverview.svelte";
  import DiscoverPrCommentKnowledge from "./DiscoverPrCommentKnowledge.svelte";
  import DiscoverPrStyle from "./DiscoverPrStyle.svelte";
  import DiscoverScopeStrip from "./DiscoverScopeStrip.svelte";
  import DiscoverSkillPage from "./DiscoverSkillPage.svelte";
  import DiscoverWarningsPage from "./DiscoverWarningsPage.svelte";
  import CommandButton from "./CommandButton.svelte";

  interface Props {
    tab: WorkspaceTab | null;
  }

  let { tab }: Props = $props();

  /** The suite stop's tooltip, the same on the Overview and on an agent page. */
  const SUITE_STOP_TITLE = "Stop the Run all sequence";

  /**
   * The agent whose work the open page reports: its own card, the Glossary
   * page's Glossary Agent, the PR pages' own agents, or the agent that owns a
   * skill page. The Overview and the warnings page report the eight-agent
   * suite instead, and only the Overview runs it.
   */
  const ownerAgent = $derived.by((): string | null => {
    if (tab === null) return null;
    if (tab.kind === "agent") return tab.resourceId;
    if (tab.kind === "glossary") return "discover-glossary";
    if (tab.kind === "pr-style") return "discover-pr-style";
    if (tab.kind === "pr-comment-knowledge") return "discover-pr-knowledge";
    if (tab.kind === "skill") {
      return DISCOVER_AGENTS.find((descriptor) => descriptor.skill === tab.resourceId)?.id ?? null;
    }
    return null;
  });
  const agentCard = $derived(ownerAgent === null ? null : discover.agent(ownerAgent));
  const agentRunActive = $derived(
    ownerAgent !== null && discover.active && discover.activeAgent === ownerAgent,
  );
  /**
   * The stop control an agent page renders. A Run all suite is one run, so
   * while it runs the control names the suite's stop even on the running
   * agent's own page; only a single agent's run says it stops that agent.
   * Both send the one `stopDiscover`, so neither names a command the server
   * does not serve.
   */
  const agentStopTitle = $derived(
    discover.runningAll ? SUITE_STOP_TITLE : "Stop this discovery agent",
  );
  const agentStopTestId = $derived(
    discover.runningAll ? "discover-stop" : "discover-agent-stop",
  );
  const barLabel = $derived(
    ownerAgent === null ? "Discover" : (discover.agent(ownerAgent)?.label ?? "Discovery agent"),
  );
  /**
   * The eight-agent suite's own run state, the same source the sidebar's
   * Overview entry reads. The Overview and the warnings page report the suite,
   * so one agent's run never paints their bar running.
   */
  const suiteState = $derived(
    discoverSuiteRunState(
      discover.runningAll,
      discover.allFailed !== null,
      discover.question !== null,
    ),
  );
  const barState = $derived(
    ownerAgent !== null
      ? (agentCard?.state ?? "idle")
      : suiteState === "answer"
        ? ("running" as const)
        : suiteState,
  );
  const barStartedAt = $derived(
    barState === "running"
      ? ownerAgent !== null
        ? (agentCard?.startedAt ?? null)
        : discover.runningAll
          ? discover.startedAt
          : null
      : null,
  );
  const barActivity = $derived(
    ownerAgent !== null
      ? agentRunActive
        ? discover.activity
        : []
      : discover.runningAll
        ? discover.activity
        : [],
  );
  const barQuestion = $derived(
    ownerAgent !== null
      ? discover.agentQuestionOf(ownerAgent)
      : discover.runningAll
        ? discover.question
        : null,
  );
  /**
   * The one last-run line an individual page shows: the same reading as its
   * sidebar entry. The Overview and the warnings page report the suite, not a
   * single agent, so they render none.
   */
  const lastRunLine = $derived(
    ownerAgent === null
      ? null
      : discoverRunSummary(
          agentCard,
          discover.agentQuestionOf(ownerAgent) !== null,
        ),
  );
</script>

{#snippet notices()}
  {#if discover.noticeError !== null || discover.interrupted}
    <div class="discover-notices">
      {#if discover.noticeError !== null}
        <p class="message" data-severity="error" data-testid="discover-error" role="alert">
          {discover.noticeError}
        </p>
      {/if}
      {#if discover.interrupted}
        <p class="message" data-severity="warning" data-testid="discover-interrupted">
          The last Discover run was interrupted. Nothing was published; the previous artifacts are
          unchanged.
        </p>
      {/if}
    </div>
  {/if}
{/snippet}

<div class="mode-body discover-body">
  {#if tab !== null &&
    [
      "overview",
      "glossary",
      "pr-style",
      "pr-comment-knowledge",
      "skill",
      "warnings",
      "agent",
    ].includes(tab.kind)}
    <AgentActivityBar
      identity={`${layout.mode}:${tab.id}`}
      label={barLabel}
      status={barState}
      activity={barActivity}
      startedAt={barStartedAt}
      waiting={barQuestion !== null}
    >
      {#snippet control()}
        {#if ownerAgent !== null}
          <!--
            A skill page is a published artifact, not a place to run its agent:
            the agent that owns it starts from its own Discovery page. Only a
            live run keeps a control here, so the operator can still stop it.
          -->
          {#if agentRunActive || tab.kind !== "skill"}
            <div class="discover-agent-controls">
              {#if ownerAgent === "discover-pr-knowledge" && !agentRunActive}
                <label class="discover-pr-count">
                  <span class="discover-pr-count__label">Pull requests</span>
                  <input
                    class="discover-pr-count__input"
                    type="text"
                    inputmode="numeric"
                    value={discover.prKnowledgeCount}
                    aria-label="Pull requests to read; 0 reads all history"
                    data-testid="discover-pr-knowledge-count"
                    oninput={(event) => discover.setPrKnowledgeCount(event.currentTarget.value)}
                  />
                </label>
              {/if}
              {#if agentRunActive}
                <CommandButton
                  bare
                  type="button"
                  class="discover-run__stop"
                  label="Stop"
                  evidence={() => discover.active}
                  command={() => discover.stop()}
                  data-testid={agentStopTestId}
                  data-command="discover.stop"
                  title={agentStopTitle}
                >
                  Stop
                </CommandButton>
              {:else if tab.kind !== "skill"}
                <CommandButton
                  variant="default"
                  label={(agentCard?.state ?? "idle") === "idle" ? "Start" : "Re-run"}
                  busyLabel={(agentCard?.state ?? "idle") === "idle"
                    ? "Starting…"
                    : "Re-running…"}
                  evidence={() => discover.agent(ownerAgent)?.state}
                  scope={() => ownerAgent}
                  command={() => discover.startAgent(ownerAgent)}
                  data-command={`discover.agent.start.${ownerAgent}`}
                  data-testid="discover-agent-start"
                  disabled={discover.agentStartDisabled(ownerAgent)}
                  title={discover.agentStartTitle(ownerAgent)}
                >
                  {(agentCard?.state ?? "idle") === "idle" ? "Start" : "Re-run"}
                </CommandButton>
              {/if}
              {#if ownerAgent === "discover-pr-knowledge" &&
                !agentRunActive &&
                discover.prKnowledgeCountError !== null}
                <span
                  class="discover-pr-count__error"
                  role="alert"
                  data-testid="discover-pr-knowledge-count-error"
                >
                  {discover.prKnowledgeCountError}
                </span>
              {/if}
            </div>
          {/if}
        {:else if tab.kind === "overview"}
          {#if discover.runningAll}
            <CommandButton
              bare
              type="button"
              class="discover-run__stop"
              label="Stop"
              evidence={() => discover.runningAll}
              command={() => discover.stop()}
              data-command="discover.stop"
              data-testid="discover-stop"
              title={SUITE_STOP_TITLE}
            >
              Stop
            </CommandButton>
          {:else}
            <CommandButton
              variant="default"
              label={discover.hasArtifacts ? "Re-discover" : "Discover project"}
              evidence={() => discover.active}
              command={() => discover.start()}
              data-command="discover.start"
              data-testid="discover-start"
              disabled={discover.startDisabled}
              title={discover.startTitle}
            >
              {discover.hasArtifacts ? "Re-discover" : "Discover project"}
            </CommandButton>
          {/if}
        {/if}
      {/snippet}
    </AgentActivityBar>
  {/if}
  {@render notices()}
  {#if lastRunLine !== null}
    <p
      class="discover-last-run"
      data-result={lastRunLine.outcome}
      data-testid="discover-last-run-line"
      title={lastRunLine.title}
    >
      {lastRunLine.text}.
    </p>
  {/if}
  <DiscoverScopeStrip editable={tab !== null && tab.kind === "overview"} />

  {#if tab === null}
    <p class="empty">No page is open. Choose Overview or Glossary from the sidebar.</p>
  {:else if tab.kind === "overview"}
    <DiscoverOverview />
  {:else if tab.kind === "glossary"}
    <DiscoverGlossaryPage />
  {:else if tab.kind === "pr-style"}
    <DiscoverPrStyle />
  {:else if tab.kind === "pr-comment-knowledge"}
    <DiscoverPrCommentKnowledge />
  {:else if tab.kind === "skill"}
    <DiscoverSkillPage skill={tab.resourceId} />
  {:else if tab.kind === "warnings"}
    <DiscoverWarningsPage />
  {:else if tab.kind === "agent"}
    <DiscoverAgentCard agent={tab.resourceId} />
  {/if}
</div>
