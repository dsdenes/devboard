<script lang="ts">
  import { DISCOVER_AGENTS } from "../../../lib/discover-agents.ts";
  import { codebase } from "../codebase.svelte";
  import { layout } from "../layout.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import { codebaseRunSummary, codebaseSuiteRunState } from "../run-state";
  import AgentActivityBar from "./AgentActivityBar.svelte";
  import CodebaseAgentCard from "./CodebaseAgentCard.svelte";
  import CodebaseGlossaryPage from "./CodebaseGlossaryPage.svelte";
  import CodebaseOverview from "./CodebaseOverview.svelte";
  import CodebasePrCommentKnowledge from "./CodebasePrCommentKnowledge.svelte";
  import CodebasePrStyle from "./CodebasePrStyle.svelte";
  import CodebaseScopeStrip from "./CodebaseScopeStrip.svelte";
  import CodebaseSkillPage from "./CodebaseSkillPage.svelte";
  import CodebaseWarningsPage from "./CodebaseWarningsPage.svelte";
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
  const agentCard = $derived(ownerAgent === null ? null : codebase.agent(ownerAgent));
  const agentRunActive = $derived(
    ownerAgent !== null && codebase.active && codebase.activeAgent === ownerAgent,
  );
  /**
   * The stop control an agent page renders. A Run all suite is one run, so
   * while it runs the control names the suite's stop even on the running
   * agent's own page; only a single agent's run says it stops that agent.
   * Both send the one `stopCodebase`, so neither names a command the server
   * does not serve.
   */
  const agentStopTitle = $derived(
    codebase.runningAll ? SUITE_STOP_TITLE : "Stop this discovery agent",
  );
  const agentStopTestId = $derived(
    codebase.runningAll ? "codebase-stop" : "codebase-agent-stop",
  );
  const barLabel = $derived(
    ownerAgent === null ? "Codebase" : (codebase.agent(ownerAgent)?.label ?? "Discovery agent"),
  );
  /**
   * The eight-agent suite's own run state, the same source the sidebar's
   * Overview entry reads. The Overview and the warnings page report the suite,
   * so one agent's run never paints their bar running.
   */
  const suiteState = $derived(
    codebaseSuiteRunState(
      codebase.runningAll,
      codebase.allFailed !== null,
      codebase.question !== null,
    ),
  );
  const barState = $derived(
    ownerAgent !== null
      ? agentCard?.state === "never run"
        ? ("idle" as const)
        : agentCard?.state === "answer"
          ? ("running" as const)
          : (agentCard?.state ?? "idle")
      : suiteState === "answer"
        ? ("running" as const)
        : suiteState,
  );
  const barStartedAt = $derived(
    barState === "running"
      ? ownerAgent !== null
        ? (agentCard?.startedAt ?? null)
        : codebase.runningAll
          ? codebase.startedAt
          : null
      : null,
  );
  const barActivity = $derived(
    ownerAgent !== null
      ? agentRunActive
        ? codebase.activity
        : []
      : codebase.runningAll
        ? codebase.activity
        : [],
  );
  const barQuestion = $derived(
    ownerAgent !== null
      ? codebase.agentQuestionOf(ownerAgent)
      : codebase.runningAll
        ? codebase.question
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
      : codebaseRunSummary(
          agentCard,
          codebase.agentQuestionOf(ownerAgent) !== null,
        ),
  );
</script>

{#snippet notices()}
  {#if codebase.noticeError !== null || codebase.interrupted}
    <div class="codebase-notices">
      {#if codebase.noticeError !== null}
        <p class="message" data-severity="error" data-testid="codebase-error" role="alert">
          {codebase.noticeError}
        </p>
      {/if}
      {#if codebase.interrupted}
        <p class="message" data-severity="warning" data-testid="codebase-interrupted">
          The last Codebase run was interrupted. Nothing was published; the previous artifacts are
          unchanged.
        </p>
      {/if}
    </div>
  {/if}
{/snippet}

<div class="mode-body codebase-body">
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
            <div class="codebase-agent-controls">
              {#if ownerAgent === "discover-pr-knowledge" && !agentRunActive}
                <label class="codebase-pr-count">
                  <span class="codebase-pr-count__label">Pull requests</span>
                  <input
                    class="codebase-pr-count__input"
                    type="text"
                    inputmode="numeric"
                    value={codebase.prKnowledgeCount}
                    aria-label="Pull requests to read; 0 reads all history"
                    data-testid="codebase-pr-knowledge-count"
                    oninput={(event) => codebase.setPrKnowledgeCount(event.currentTarget.value)}
                  />
                </label>
              {/if}
              {#if agentRunActive}
                <CommandButton
                  bare
                  type="button"
                  class="codebase-run__stop"
                  label="Stop"
                  evidence={() => codebase.active}
                  command={() => codebase.stop()}
                  data-testid={agentStopTestId}
                  data-command="codebase.stop"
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
                  evidence={() => codebase.agent(ownerAgent)?.state}
                  scope={() => ownerAgent}
                  command={() => codebase.startAgent(ownerAgent)}
                  data-command={`codebase.agent.start.${ownerAgent}`}
                  data-testid="codebase-agent-start"
                  disabled={codebase.agentStartDisabled(ownerAgent)}
                  title={codebase.agentStartTitle(ownerAgent)}
                >
                  {(agentCard?.state ?? "idle") === "idle" ? "Start" : "Re-run"}
                </CommandButton>
              {/if}
              {#if ownerAgent === "discover-pr-knowledge" &&
                !agentRunActive &&
                codebase.prKnowledgeCountError !== null}
                <span
                  class="codebase-pr-count__error"
                  role="alert"
                  data-testid="codebase-pr-knowledge-count-error"
                >
                  {codebase.prKnowledgeCountError}
                </span>
              {/if}
            </div>
          {/if}
        {:else if tab.kind === "overview"}
          {#if codebase.runningAll}
            <CommandButton
              bare
              type="button"
              class="codebase-run__stop"
              label="Stop"
              evidence={() => codebase.runningAll}
              command={() => codebase.stop()}
              data-command="codebase.stop"
              data-testid="codebase-stop"
              title={SUITE_STOP_TITLE}
            >
              Stop
            </CommandButton>
          {:else}
            <CommandButton
              variant="default"
              label={codebase.hasArtifacts ? "Re-crawl" : "Crawl project"}
              evidence={() => codebase.active}
              command={() => codebase.start()}
              data-command="codebase.start"
              data-testid="codebase-start"
              disabled={codebase.startDisabled}
              title={codebase.startTitle}
            >
              {codebase.hasArtifacts ? "Re-crawl" : "Crawl project"}
            </CommandButton>
          {/if}
        {/if}
      {/snippet}
    </AgentActivityBar>
  {/if}
  {@render notices()}
  {#if lastRunLine !== null}
    <p
      class="codebase-last-run"
      data-result={lastRunLine.outcome}
      data-testid="codebase-last-run-line"
      title={lastRunLine.title}
    >
      {lastRunLine.text}.
    </p>
  {/if}
  <CodebaseScopeStrip editable={tab !== null && tab.kind === "overview"} />

  {#if tab === null}
    <p class="empty">No page is open. Choose Overview or Glossary from the sidebar.</p>
  {:else if tab.kind === "overview"}
    <CodebaseOverview />
  {:else if tab.kind === "glossary"}
    <CodebaseGlossaryPage />
  {:else if tab.kind === "pr-style"}
    <CodebasePrStyle />
  {:else if tab.kind === "pr-comment-knowledge"}
    <CodebasePrCommentKnowledge />
  {:else if tab.kind === "skill"}
    <CodebaseSkillPage skill={tab.resourceId} />
  {:else if tab.kind === "warnings"}
    <CodebaseWarningsPage />
  {:else if tab.kind === "agent"}
    <CodebaseAgentCard agent={tab.resourceId} />
  {/if}
</div>
