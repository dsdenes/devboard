<script lang="ts">
  import { conceptTitle, contextTitle } from "../discover-glossary";
  import { labelText, TABS } from "../discover-format";
  import { DISCOVER_AGENTS } from "../../../lib/discover-agents.ts";
  import { discover } from "../discover.svelte";
  import { glossaryView } from "../discover-glossary-view.svelte";
  import { layout } from "../layout.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import type { Glossary } from "../types";
  import { discoverRunSummary, discoverSuiteRunState } from "../run-state";
  import AgentActivityBar from "./AgentActivityBar.svelte";
  import DiscoverAgentCard from "./DiscoverAgentCard.svelte";
  import DataTable from "./DataTable.svelte";
  import DiscoverOverview from "./DiscoverOverview.svelte";
  import DiscoverPrCommentKnowledge from "./DiscoverPrCommentKnowledge.svelte";
  import DiscoverPrStyle from "./DiscoverPrStyle.svelte";
  import DiscoverScopeStrip from "./DiscoverScopeStrip.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import Input from "./ui/input.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    tab: WorkspaceTab | null;
  }

  let { tab }: Props = $props();

  /**
   * Three columns, not four: a definition and the code that uses the term
   * answer one question — what the term means here — so they share a cell
   * instead of the usage being stranded at the far right of a wide table.
   */
  const GLOSSARY_COLUMNS = [
    { id: "title", header: "Term", accessorKey: "title" },
    { id: "significance", header: "Significance", accessorKey: "significance" },
    { id: "definition", header: "Definition", accessorKey: "definition" },
  ];
  const GLOSSARY_WIDTHS = {
    title: "230px",
    significance: "128px",
  };

  /**
   * The usage chips one row shows. The usage is the least of a term's three
   * facts, so the row names its three most-referenced identifiers and counts
   * the rest instead of growing a chip wall that buries the definition.
   */
  const EXAMPLE_CHIPS = 3;

  /** The suite stop's tooltip, the same on the Overview and on an agent page. */
  const SUITE_STOP_TITLE = "Stop the Run all sequence";

  const activeSkill = $derived(tab?.kind === "skill" ? tab.resourceId : null);
  const skillText = $derived(activeSkill === null ? "" : discover.skillText(activeSkill));
  const skillTab = $derived(
    activeSkill === null ? null : (TABS.find((entry) => entry.skill === activeSkill) ?? null),
  );
  const skillState = $derived(
    activeSkill === null ? "pending" : discover.skillState(activeSkill),
  );
  const skillStateTone = $derived(
    skillState === "generated"
      ? "success"
      : skillState === "edited"
        ? "warning"
        : skillState === "missing"
          ? "error"
          : "muted",
  );
  const skillStateLabel = $derived(
    skillState === "missing"
      ? "Live file missing"
      : skillState === "pending"
        ? "Not generated yet"
        : skillState,
  );

  const totalTerms = $derived(
    discover.contexts.reduce(
      (total, context) =>
        total + context.concepts.filter((concept) => concept.status !== "invalidated").length,
      0,
    ),
  );
  /** Every recorded term, the rejected ones included: the subtitle's denominator. */
  const recordedTerms = $derived(
    discover.contexts.reduce(
      (total, context) => total + (Array.isArray(context.concepts) ? context.concepts.length : 0),
      0,
    ),
  );
  /** The recorded terms a crawl decision rejected; no filter can bring one back. */
  const invalidatedTerms = $derived(recordedTerms - totalTerms);
  /** The mirrored contexts the glossary view's search and floor leave listed. */
  const filteredContexts = $derived(
    glossaryView.filteredContexts(discover.contexts, discover.glossarySignificance),
  );
  const visibleTerms = $derived(
    filteredContexts.reduce((total, context) => total + context.concepts.length, 0),
  );
  /** The glossary's identity line: the term count and the filter it reflects. */
  const glossarySubtitle = $derived(
    `${visibleTerms} of ${totalTerms} terms ${
      discover.glossaryHasScores && glossaryView.significantOnly
        ? `at or above a significance floor of ${glossaryView.threshold}`
        : discover.glossaryHasScores
          ? "with no significance floor applied"
          : "with no significance scores published"
    } across ${discover.contexts.length} ${
      discover.contexts.length === 1 ? "bounded context" : "bounded contexts"
    }.`,
  );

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

  function clearGlossaryFilters(): void {
    glossaryView.reset();
  }

  /**
   * The score band one bounded context's listed terms fall in. It reads beside
   * the context's term count and lets the operator skip a context whose terms
   * all score low without reading its rows.
   */
  function significanceSpread(context: Glossary): string {
    const scores = context.concepts
      .map((concept) => discover.significanceFor(context.boundedContext, concept.id)?.score)
      .filter((score): score is number => score !== undefined);
    if (scores.length === 0) return "";
    const low = Math.min(...scores);
    const high = Math.max(...scores);
    return low === high ? `${high}` : `${low}–${high}`;
  }
</script>

{#snippet glossaryCell(row: Record<string, unknown>, columnId: string)}
  {#if columnId === "title"}
    <strong class="discover-term__name">{String(row.title ?? "")}</strong>
  {:else if columnId === "significance"}
    {#if typeof row.significance === "number"}
      <span class="discover-score" title={String(row.significanceReason ?? "")}>
        <span class="discover-score__value">{row.significance}</span>
        <span class="discover-score__track" aria-hidden="true">
          <span class="discover-score__fill" style:width={`${row.significance}%`}></span>
        </span>
      </span>
    {:else}
      <span class="muted">—</span>
    {/if}
  {:else if columnId === "definition"}
    <span class="discover-term__body">
      <span class="discover-term__definition">{String(row.definition ?? "")}</span>
      {#if Array.isArray(row.examples) && row.examples.length > 0}
        {@const examples = row.examples as string[]}
        {@const shown = examples.slice(0, EXAMPLE_CHIPS)}
        <span class="discover-examples">
          {#each shown as example (example)}
            <code class="code-chip">{example}</code>
          {/each}
          {#if examples.length > shown.length}
            <span
              class="discover-examples__more"
              title={examples.slice(EXAMPLE_CHIPS).join(", ")}
            >+{examples.length - shown.length}</span>
          {/if}
        </span>
      {/if}
    </span>
  {:else}
    {String(row[columnId] ?? "")}
  {/if}
{/snippet}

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

{#snippet glossaryPanel()}
  <div
    class="scroll-column discover-page discover-glossary"
    data-testid="discover-panel"
    data-tab="glossary"
    aria-label="Discover glossary"
  >
    <PageHeader flat titleWrap wideActions title="Glossary" subtitle={glossarySubtitle}>
      {#snippet actions()}
        <div class="discover-glossary-controls">
          <Input
            id="discover-glossary-search"
            class="discover-search"
            type="search"
            value={glossaryView.search}
            oninput={(event) => glossaryView.setSearch(event.currentTarget.value)}
            placeholder="Search terms"
            aria-label="Search glossary terms"
            data-testid="discover-glossary-search"
          />
          <div class="discover-glossary-filters">
            <label class="discover-toggle">
              <input
                type="checkbox"
                checked={glossaryView.significantOnly}
                disabled={!discover.glossaryHasScores}
                aria-label="Significant only"
                data-testid="discover-glossary-significant"
                onchange={(event) => glossaryView.setSignificantOnly(event.currentTarget.checked)}
              />
              <span class="discover-toggle__track" aria-hidden="true"></span>
              <span class="discover-toggle__label">Significant only</span>
            </label>
            <span class="discover-glossary-divider" aria-hidden="true"></span>
            <label class="discover-floor">
              <span class="discover-floor__label">Floor</span>
              <input
                class="discover-floor__input"
                type="range"
                min="0"
                max="100"
                step="1"
                value={glossaryView.threshold}
                disabled={!discover.glossaryHasScores || !glossaryView.significantOnly}
                aria-label="Significance floor a term needs to be listed"
                data-testid="discover-glossary-threshold"
                oninput={(event) => glossaryView.setThreshold(event.currentTarget.valueAsNumber)}
              />
              <output class="discover-floor__value">≥ {glossaryView.threshold}</output>
            </label>
          </div>
        </div>
      {/snippet}
    </PageHeader>

    {#if discover.contexts.length === 0}
      <section class="panel">
        <div class="panel__body">
          <p class="empty" data-testid="discover-glossary-unpublished">
            No glossary is published. Start the Glossary Agent to collect one.
          </p>
        </div>
      </section>
    {:else if totalTerms === 0 && invalidatedTerms > 0}
      <section class="panel discover-filter-empty" data-testid="discover-glossary-invalidated">
        <div class="panel__body discover-filter-empty__body">
          <p class="empty">
            Every recorded term was invalidated. The glossary is published with no active term
            left, and no search or significance filter can restore one.
          </p>
        </div>
      </section>
    {:else if totalTerms === 0}
      <section class="panel">
        <div class="panel__body">
          <p class="empty" data-testid="discover-glossary-termless">
            No term is recorded in the published glossary.
          </p>
        </div>
      </section>
    {:else if filteredContexts.length === 0}
      <section class="panel discover-filter-empty" data-testid="discover-glossary-empty">
        <div class="panel__body discover-filter-empty__body">
          <p class="empty">
            No term matches the current search and significance filter. The glossary is published;
            only this view is filtered.
          </p>
          <Button variant="outline" onclick={clearGlossaryFilters}>Clear filters</Button>
        </div>
      </section>
    {:else}
      <div class="discover-glossary__list">
        {#each filteredContexts as context (context.boundedContext)}
          <section
            class="panel discover-card"
            data-testid="discover-context"
            data-context={context.boundedContext}
          >
            <div class="panel__header">
              <h2 class="panel__title">{contextTitle(context)}</h2>
              <span class="panel__subtitle">
                {context.concepts.length} {context.concepts.length === 1 ? "term" : "terms"}{significanceSpread(
                  context,
                )
                  ? ` · ${significanceSpread(context)}`
                  : ""}
              </span>
            </div>
            <div class="panel__body panel__body--flush">
              <DataTable
                columns={GLOSSARY_COLUMNS}
                rows={context.concepts.map((concept) => {
                  const usage = discover.usageFor(context.boundedContext, concept.id);
                  const score = discover.significanceFor(context.boundedContext, concept.id);
                  return {
                    ...concept,
                    title: conceptTitle(concept),
                    definition: labelText(concept.definitions) || "No definition recorded.",
                    significance: score?.score ?? null,
                    significanceReason: score?.reason ?? "",
                    examples: usage.examples,
                  };
                })}
                rowTestId="discover-term"
                rowAttrs={(row) => ({
                  "data-context": context.boundedContext,
                  "data-id": String(row.id ?? ""),
                  "data-status": String(row.status ?? ""),
                  "data-significance":
                    typeof row.significance === "number" ? String(row.significance) : "",
                  "data-examples": Array.isArray(row.examples) ? row.examples.join(",") : "",
                })}
                cell={glossaryCell}
                columnWidths={GLOSSARY_WIDTHS}
                full
                wrap
              />
            </div>
          </section>
        {/each}
      </div>
    {/if}
  </div>
{/snippet}

{#snippet skillPanel()}
  {#if activeSkill === null || skillTab === null}
    <p class="empty">No skill selected.</p>
  {:else}
    <div
      class="discover-skill-page"
      data-testid="discover-panel"
      data-tab={skillTab.id}
      aria-label={skillTab.label}
    >
      <PageHeader flat titleWrap title={skillTab.label} testid="discover-skill-header" />

      <div class="discover-skill" data-testid="discover-skill" data-name={activeSkill}>
        <div class="panel discover-skill__panel">
          <div class="panel__header discover-skill__header">
            <div class="discover-skill__identity">
              <h2
                class="panel__title mono discover-skill__title"
                title={`${activeSkill}/SKILL.md`}
              >
                <span class="code-chip discover-skill__path">
                  <span class="discover-skill__name">{activeSkill}</span><span
                    class="discover-skill__file">/SKILL.md</span
                  >
                </span>
              </h2>
            </div>
            <span
              class="discover-skill__state"
              data-testid="discover-skill-state"
              data-state={skillState}
              data-tone={skillStateTone}
            >
              <span class="discover-skill__state-dot" aria-hidden="true"></span>
              <span class="discover-skill__state-word">{skillStateLabel}</span>
            </span>
          </div>
          <div class="grow discover-skill__body">
            {#if skillState === "pending"}
              <p class="empty discover-skill__pending" data-testid="discover-skill-pending">
                No Discover agent has generated this file yet. Start the agent above to create it.
              </p>
            {:else}
              <pre class="discover-skill__text mono" data-testid="discover-skill-text" aria-label={`${activeSkill} skill text`}>{skillText}</pre>
            {/if}
          </div>
        </div>
      </div>
    </div>
  {/if}
{/snippet}

{#snippet warningsPanel()}
  <div
    class="scroll-column discover-page"
    data-testid="discover-panel"
    data-tab="warnings"
    aria-label="Discover warnings"
  >
    <PageHeader
      flat
      titleWrap
      title="Warnings"
      subtitle={`${discover.displayedWarnings.length} ${
        discover.displayedWarnings.length === 1 ? "warning" : "warnings"
      } recorded while validating the published artifacts.`}
      testid="discover-warnings-header"
    />

    <section class="panel">
      <div class="panel__header">
        <h2 class="panel__title">Artifact warnings</h2>
      </div>
      <div class="panel__body panel__body--flush">
        {#if discover.displayedWarnings.length === 0}
          <p class="empty">No warnings. The published artifacts validated cleanly.</p>
        {:else}
          <ol class="discover-warning-list">
            {#each discover.displayedWarnings as warning, index (index)}
              <li class="discover-warning" data-testid="discover-warning">{warning}</li>
            {/each}
          </ol>
        {/if}
      </div>
    </section>
  </div>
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
    {@render glossaryPanel()}
  {:else if tab.kind === "pr-style"}
    <DiscoverPrStyle />
  {:else if tab.kind === "pr-comment-knowledge"}
    <DiscoverPrCommentKnowledge />
  {:else if tab.kind === "skill"}
    {@render skillPanel()}
  {:else if tab.kind === "warnings"}
    {@render warningsPanel()}
  {:else if tab.kind === "agent"}
    <DiscoverAgentCard agent={tab.resourceId} />
  {/if}
</div>
