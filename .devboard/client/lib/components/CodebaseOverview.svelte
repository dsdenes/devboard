<script lang="ts">
  import {
    COMMAND_LABELS,
    HIDDEN_LEAVES,
    humanize,
    implementedTiers,
    isLeaf,
    leafLines,
    observedTexts,
    pyramidTiers,
    pyramidTestCount,
    recordItems,
    scalarText,
    sectionEntries,
    sectionLeaf,
    SKILL_TABS,
    technologyName,
    unknownText,
  } from "../codebase-format";
  import { connection } from "../connection.svelte";
  import { codebase } from "../codebase.svelte";
  import { layout } from "../layout.svelte";
  import { codebaseRunSummary } from "../run-state";
  import type { CodebaseAgentState, Leaf } from "../types";
  import DataTable from "./DataTable.svelte";
  import CodebaseQuestionPanel from "./CodebaseQuestionPanel.svelte";
  import Button from "./ui/button.svelte";
  import PageHeader from "./ui/page-header.svelte";

  const COMMAND_COLUMNS = [
    { id: "label", header: "Task", accessorKey: "label" },
    { id: "value", header: "Command", accessorKey: "value" },
  ];
  const COMMAND_WIDTHS = { label: "96px" };
  const LEVEL_COLUMNS = [
    { id: "level", header: "Level", accessorKey: "level" },
    { id: "tests", header: "Tests", accessorKey: "tests" },
    { id: "command", header: "Command", accessorKey: "command" },
  ];
  const QUALITY_GATE_COLUMNS = [
    { id: "gate", header: "Quality gate", accessorKey: "gate" },
  ];
  const QUALITY_GATE_WIDTHS = { gate: "220px" };
  interface ContextRow {
    name: string;
    responsibility: string;
    entryPoints: string[];
  }

  const MONO_FIELDS = new Set(["artifact", "defaultBranch", "manifests"]);

  /** Platform leaves that name technologies rather than facts about them. */
  const TECHNOLOGY_FIELDS = new Set(["languages", "runtimes"]);

  const sheet = $derived(codebase.sheet);
  const freshness = $derived(codebase.freshness);
  const definition = $derived(sectionLeaf(sheet, "definition"));
  const definitionText = $derived(
    definition === undefined || definition.confidence === "unknown"
      ? ""
      : scalarText(definition.value).trim(),
  );
  const projectPath = $derived(
    codebase.shownUrl ??
      (freshness?.project ?? (connection.projectPath.trim().length > 0 ? connection.projectPath : "")),
  );
  const projectName = $derived(codebase.repository ?? (baseName(projectPath) || "Codebase"));

  const commandsSection = $derived(
    typeof sheet?.commands === "object" && sheet.commands !== null
      ? (sheet.commands as Record<string, unknown>)
      : null,
  );
  let commandsOpen = $state(false);
  const allCommandRows = $derived(
    commandRowsOf(commandsSection, codebase.testCommand),
  );
  const foundCommandRows = $derived(allCommandRows.filter((row) => row.missing === false));
  const commandRows = $derived(commandsOpen ? allCommandRows : foundCommandRows);
  const testingSection = $derived(
    typeof sheet?.testing === "object" && sheet.testing !== null ? sheet.testing : null,
  );
  const levels = $derived(sectionLeaf(testingSection, "levels"));
  const recordedTiers = $derived(pyramidTiers(levels));
  const tiers = $derived(implementedTiers(recordedTiers));
  const testTotal = $derived(pyramidTestCount(tiers));
  const levelRows = $derived(
    tiers.map((tier) => {
      const parsed = Number.parseInt(tier.tests, 10);
      const tests = Number.isFinite(parsed) ? parsed : 0;
      return {
        level: humanize(tier.level),
        tests: `${tests} ${tests === 1 ? "test" : "tests"}`,
        command: tier.command.length > 0 ? codebase.aliasFor(tier.command) : "",
        rawLevel: tier.level,
      };
    }),
  );

  const qualityGatesLeaf = $derived(sectionLeaf(sheet?.ci, "qualityGates"));
  const qualityGateRows = $derived(
    recordItems(qualityGatesLeaf)
      .map((record) => ({
        gate: scalarText(record.name).trim(),
      }))
      .filter((row) => row.gate.length > 0),
  );
  const hasQualityGates = $derived(
    qualityGatesLeaf !== undefined &&
      (qualityGatesLeaf.confidence === "unknown" || qualityGateRows.length > 0),
  );

  const runtimeSection = $derived(visibleSection(sheet?.runtime, HIDDEN_LEAVES.runtime ?? []));

  const deploymentSection = $derived(
    visibleSection(sheet?.deployment, HIDDEN_LEAVES.deployment ?? []),
  );
  const ciSection = $derived(visibleSection(sheet?.ci, HIDDEN_LEAVES.ci ?? []));
  const branchingSection = $derived(visibleSection(sheet?.branching, []));
  const hasDelivery =
    $derived(
      Object.keys(deploymentSection).length > 0 ||
        Object.keys(ciSection).length > 0 ||
        Object.keys(branchingSection).length > 0,
    );

  const stackLeaf = $derived(sectionLeaf(sheet, "stack"));
  const stackLines = $derived(observedTexts(stackLeaf, technologyName));

  const architectureSection = $derived(sheet?.architecture);
  const hasArchitecture = $derived(
    typeof architectureSection === "object" && architectureSection !== null,
  );
  const contextsLeaf = $derived(sectionLeaf(architectureSection, "contexts"));
  const sharedKernelsLeaf = $derived(sectionLeaf(architectureSection, "sharedKernels"));
  const sharedKernelValues = $derived(observedTexts(sharedKernelsLeaf));
  const contextRows: ContextRow[] = $derived(
    recordItems(contextsLeaf)
      .map((record) => {
        const entryPoints = Array.isArray(record.entryPoints)
          ? record.entryPoints.map((entry) => scalarText(entry).trim()).filter(Boolean)
          : [];
        return {
          name: scalarText(record.name).trim(),
          responsibility: scalarText(record.responsibility).trim(),
          entryPoints: [...new Set(entryPoints)],
        };
      })
      .filter((row) => row.name.length > 0),
  );
  const externalBoundariesLeaf = $derived(
    sectionLeaf(architectureSection, "externalBoundaries"),
  );
  /** The external systems the crawl observed; an empty list keeps its own line. */
  const externalBoundarySystems = $derived(observedTexts(externalBoundariesLeaf));

  function baseName(value: string): string {
    const trimmed = value.replace(/[\\/]+$/, "");
    const parts = trimmed.split(/[\\/]+/);
    return parts[parts.length - 1] ?? trimmed;
  }

  function leafText(leaf: Leaf): string {
    return leafLines(leaf.value).join(", ");
  }

  /** A fact line; a technology inventory drops the versions the crawl appended. */
  function factText(key: string, leaf: Leaf): string {
    if (!TECHNOLOGY_FIELDS.has(key)) return leafText(leaf);
    return leafLines(leaf.value).map(technologyName).join(", ");
  }

  function visibleSection(section: unknown, hidden: string[]): Record<string, unknown> {
    if (typeof section !== "object" || section === null) return {};
    return Object.fromEntries(
      Object.entries(section).filter(([key, entry]) => !hidden.includes(key) && isLeaf(entry)),
    );
  }

  function commandRowsOf(
    section: Record<string, unknown> | null,
    testCommand: string,
  ): Array<Record<string, unknown>> {
    if (section === null) return [];
    const rows: Array<Record<string, unknown>> = [];
    for (const [key, label] of Object.entries(COMMAND_LABELS)) {
      const leaf = section[key];
      const known = isLeaf(leaf) && leaf.confidence !== "unknown";
      if (known) {
        const command = codebase.aliasFor(scalarText(leaf.value));
        // A try-out that only aliases the suite is the same command, not a gap.
        if (key === "tryOut" && testCommand.length > 0 && command === testCommand) continue;
        rows.push({ key, label, value: command, missing: false });
        continue;
      }
      rows.push({
        key,
        label,
        value: "",
        missing: true,
        reason: isLeaf(leaf) && leaf.confidence === "unknown"
          ? unknownText(leaf)
          : "No command was recorded.",
      });
    }
    return rows;
  }

  function discoveredLabel(value: string): string {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return value;
    return new Intl.DateTimeFormat(undefined, {
      dateStyle: "medium",
      timeStyle: "short",
    }).format(date);
  }

  function openAgent(agent: CodebaseAgentState): void {
    layout.openTab("codebase", {
      id: agent.id,
      kind: "agent",
      resourceId: agent.id,
      title: agent.label,
    });
  }

  function knownFacts(section: Record<string, unknown>): Array<[string, Leaf]> {
    return sectionEntries(section, []).filter(([, leaf]) => leaf.confidence !== "unknown");
  }
</script>

{#snippet factValue(key: string, leaf: Leaf)}
  {#if key === "manifests"}
    {#each leafLines(leaf.value) as line, index (index)}
      {@const href = codebase.pathLink(line)}
      {#if index > 0}, {/if}
      {#if href === null}
        <span>{line}</span>
      {:else}
        <a class="code-chip code-chip--link" href={href} title="Open in VS Code">{line}</a>
      {/if}
    {/each}
  {:else}
    {factText(key, leaf)}
  {/if}
{/snippet}

{#snippet factList(section: Record<string, unknown>)}
  {@const facts = knownFacts(section)}
  {#if facts.length === 0}
    <p class="empty">Not observed.</p>
  {:else}
    <dl class="codebase-facts">
      {#each facts as [key, leaf] (key)}
        <div class="codebase-fact">
          <dt>{humanize(key)}</dt>
          <dd class:codebase-mono={MONO_FIELDS.has(key)}>{@render factValue(key, leaf)}</dd>
        </div>
      {/each}
    </dl>
  {/if}
{/snippet}

{#snippet chipList(lines: string[])}
  <div class="codebase-chips">
    {#each lines as line, index (index)}
      {@const href = codebase.repositoryLink(line)}
      {#if href === null}
        <code class="code-chip">{line}</code>
      {:else}
        <a
          class="code-chip code-chip--link"
          href={href}
          target="_blank"
          rel="noreferrer noopener"
          title="Open the repository"
        >
          {line}
        </a>
      {/if}
    {/each}
  </div>
{/snippet}

{#snippet plainChips(lines: string[], testid: string | undefined = undefined)}
  <div class="codebase-chips" data-testid={testid}>
    {#each lines as line (line)}
      <code class="code-chip">{line}</code>
    {/each}
  </div>
{/snippet}

{#snippet pathChips(lines: string[], testid: string | undefined = undefined)}
  <div class="codebase-chips" data-testid={testid}>
    {#each lines as line, index (index)}
      {@const href = codebase.pathLink(line)}
      {#if href === null}
        <code class="code-chip">{line}</code>
      {:else}
        <a class="code-chip code-chip--link" href={href} title="Open in VS Code">{line}</a>
      {/if}
    {/each}
  </div>
{/snippet}

{#snippet levelCell(row: Record<string, unknown>, columnId: string)}
  {#if columnId === "command"}
    {#if String(row.command ?? "").length > 0}
      <code class="code-chip">$ {String(row.command)}</code>
    {:else}
      <span class="muted">—</span>
    {/if}
  {:else}
    {String(row[columnId] ?? "")}
  {/if}
{/snippet}

{#snippet qualityGateCell(row: Record<string, unknown>)}
  <span class="codebase-quality-gate__name">{String(row.gate ?? "")}</span>
{/snippet}

{#snippet commandCell(row: Record<string, unknown>, columnId: string)}
  {#if columnId === "value"}
    {#if row.missing === true}
      <span class="muted codebase-command-missing" title={String(row.reason ?? "")}>not found</span>
    {:else}
      <code class="code-chip">$ {String(row.value ?? "")}</code>
    {/if}
  {:else}
    <span class="codebase-command-label" class:muted={row.missing === true}>
      {String(row.label ?? "")}
    </span>
  {/if}
{/snippet}

{#snippet sheetRail()}
  <div class="codebase-rail">
    <section class="panel codebase-card" data-testid="codebase-card" data-field="runtime">
      <div class="panel__header">
        <h2 class="panel__title">Platform</h2>
      </div>
      <div class="panel__body">
        {@render factList(runtimeSection)}
      </div>
    </section>

    {#if hasDelivery}
      <section class="panel codebase-card" data-testid="codebase-card" data-field="delivery">
        <div class="panel__header">
          <h2 class="panel__title">Delivery</h2>
        </div>
        <div class="panel__body">
          {#if Object.keys(deploymentSection).length > 0}
            <div class="codebase-subblock">
              <h3 class="codebase-subblock__title">Deployment</h3>
              {@render factList(deploymentSection)}
            </div>
          {/if}
          {#if Object.keys(ciSection).length > 0}
            <div class="codebase-subblock">
              <h3 class="codebase-subblock__title">CI</h3>
              {@render factList(ciSection)}
            </div>
          {/if}
          {#if Object.keys(branchingSection).length > 0}
            <div class="codebase-subblock">
              <h3 class="codebase-subblock__title">Branching</h3>
              {@render factList(branchingSection)}
            </div>
          {/if}
        </div>
      </section>
    {/if}

    {#if stackLines.length > 0}
      <section class="panel codebase-card" data-testid="codebase-card" data-field="stack">
        <div class="panel__header">
          <h2 class="panel__title">Stack</h2>
          <span class="panel__subtitle">
            {stackLines.length}
            {stackLines.length === 1 ? "entry" : "entries"}
          </span>
        </div>
        <div class="panel__body">
          {@render chipList(stackLines)}
        </div>
      </section>
    {/if}

    {#if hasArchitecture && externalBoundariesLeaf !== undefined}
      <section
        class="panel codebase-card"
        data-testid="codebase-card"
        data-field="external-boundaries"
      >
        <div class="panel__header">
          <h2 class="panel__title">External boundaries</h2>
          {#if externalBoundarySystems.length > 0}
            <span class="panel__subtitle">
              {externalBoundarySystems.length}
              {externalBoundarySystems.length === 1 ? "system" : "systems"}
            </span>
          {/if}
        </div>
        <div class="panel__body">
          {#if externalBoundariesLeaf.confidence === "unknown"}
            <p class="empty" data-testid="codebase-external-boundaries">
              {unknownText(externalBoundariesLeaf)}
            </p>
          {:else if externalBoundarySystems.length > 0}
            {@render plainChips(externalBoundarySystems, "codebase-external-boundaries")}
          {:else}
            <p class="empty" data-testid="codebase-external-boundaries">
              None detected.
            </p>
          {/if}
        </div>
      </section>
    {/if}

    {#if hasArchitecture && sharedKernelsLeaf !== undefined}
      <section class="panel codebase-card" data-testid="codebase-card" data-field="shared-kernels">
        <div class="panel__header">
          <h2 class="panel__title">Shared kernels</h2>
          {#if sharedKernelValues.length > 0}
            <span class="panel__subtitle">
              {sharedKernelValues.length}
              {sharedKernelValues.length === 1 ? "kernel" : "kernels"}
            </span>
          {/if}
        </div>
        <div class="panel__body">
          {#if sharedKernelsLeaf.confidence === "unknown"}
            <p class="empty">{unknownText(sharedKernelsLeaf)}</p>
          {:else if sharedKernelValues.length > 0}
            {@render pathChips(sharedKernelValues, "codebase-shared-kernels")}
          {:else}
            <p class="empty">No shared kernel was detected.</p>
          {/if}
        </div>
      </section>
    {/if}
  </div>
{/snippet}

<div
  class="scroll-column codebase-page"
  data-testid="codebase-panel"
  data-tab="overview"
  aria-label="Codebase overview"
>
  <PageHeader
    flat
    title={projectName}
    titleTooltip={projectPath || projectName}
    subtitle={definitionText.length > 0 ? definitionText : undefined}
    testid="codebase-overview-header"
  >
    {#snippet meta()}
      {#if codebase.hasArtifacts && freshness !== null}
        <p class="codebase-page__meta" data-testid="codebase-freshness">
          <span>{discoveredLabel(freshness.discoveredAt)}</span>
        </p>
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if codebase.busy !== null}
        <span class="muted">{codebase.busy}</span>
      {/if}
    {/snippet}
  </PageHeader>

  <CodebaseQuestionPanel />

  <section class="panel codebase-card" data-testid="codebase-agents">
    <div class="panel__header">
      <h2 class="panel__title">Discovery agents</h2>
      <span class="panel__subtitle">{codebase.agents.length}</span>
    </div>
    <div class="panel__body">
      <div class="codebase-agent-grid">
        {#each codebase.agents as agent (agent.id)}
          {@const summary = codebaseRunSummary(
            agent,
            codebase.agentQuestionOf(agent.id) !== null,
          )}
          <Button
            bare
            class="codebase-agent-tile"
            data-testid="codebase-agent-widget"
            data-agent={agent.id}
            data-state={agent.state}
            title={summary.title}
            onclick={() => openAgent(agent)}
          >
            <span class="codebase-agent-tile__label">{agent.label}</span>
            <span
              class="codebase-agent-tile__artifact"
              data-testid="codebase-agent-artifact"
              data-exists={agent.artifact?.exists === true ? "true" : "false"}
            >
              {agent.artifact?.exists === true
                ? (agent.artifact.path ?? agent.artifact.name ?? "Published")
                : "No published artifact"}
            </span>
            <span class="codebase-agent-tile__state" data-testid="codebase-agent-run">
              {summary.text}
            </span>
          </Button>
        {/each}
      </div>
    </div>
  </section>

  {#if codebase.setup.length > 0}
    <section class="panel codebase-card" data-testid="codebase-setup">
      <div class="panel__header">
        <h2 class="panel__title">Setup</h2>
      </div>
      <div class="panel__body">
        <div class="codebase-setup-grid">
          {#each codebase.setup as step (step.id)}
            <article
              class="codebase-setup-step"
              data-testid="codebase-setup-step"
              data-step={step.id}
              data-satisfied={step.satisfied ? "true" : "false"}
            >
              <div class="codebase-setup-step__head">
                <h3 class="codebase-setup-step__title">{step.label}</h3>
                <span class="badge" data-tone={step.satisfied ? "accent" : "warning"}>
                  {step.satisfied ? "Ready" : "Needs setup"}
                </span>
              </div>
              {#if step.satisfied}
                <p class="muted">This one-time setup is complete.</p>
              {:else if step.running}
                <span class="badge" data-tone="accent" data-testid="codebase-setup-running">
                  Running
                </span>
                {#if codebase.setupActivity.length > 0}
                  <ul class="codebase-setup-step__activity" data-testid="codebase-setup-activity">
                    {#each codebase.setupActivity as line, index (index)}
                      <li>{line}</li>
                    {/each}
                  </ul>
                {/if}
                <Button
                  size="sm"
                  data-testid="codebase-setup-stop"
                  data-step={step.id}
                  onclick={() => codebase.stopSetup()}
                >
                  Stop setup
                </Button>
              {:else}
                <ul class="codebase-setup-step__reasons" data-testid="codebase-setup-reasons">
                  {#each step.reasons as reason, index (index)}
                    <li>{reason}</li>
                  {/each}
                </ul>
                <Button
                  size="sm"
                  data-testid="codebase-setup-start"
                  data-step={step.id}
                  disabled={codebase.setupStartTitle(step.id) !== undefined}
                  title={codebase.setupStartTitle(step.id) ?? "Start this setup run"}
                  onclick={() => codebase.startSetup(step.id)}
                >
                  Start setup
                </Button>
              {/if}
              {#if step.error !== null}
                <p
                  class="message"
                  data-severity="error"
                  data-testid="codebase-setup-error"
                  role="alert"
                >
                  {step.error}
                </p>
              {/if}
            </article>
          {/each}
        </div>
      </div>
    </section>
  {/if}

  {#if codebase.hasArtifacts && sheet !== null}
    <div class="codebase-sheet" data-testid="codebase-sheet">
      {@render sheetRail()}
      <div class="codebase-col">
        {#if commandsSection !== null}
          <section class="panel codebase-card" data-testid="codebase-card" data-field="commands">
            <div class="panel__header">
              <h2 class="panel__title">Commands</h2>
              <Button
                bare
                type="button"
                class="codebase-coverage"
                data-testid="codebase-command-coverage"
                aria-expanded={commandsOpen}
                aria-controls="codebase-command-table"
                title={commandsOpen
                  ? "Hide the commands that were not found"
                  : "Show every command slot, including the ones that were not found"}
                onclick={() => (commandsOpen = !commandsOpen)}
              >
                {foundCommandRows.length}
                of {allCommandRows.length} found
              </Button>
            </div>
            <div class="panel__body">
              {#if isLeaf(commandsSection)}
                <p class="empty">{unknownText(commandsSection)}</p>
              {:else}
                <div id="codebase-command-table">
                  <DataTable
                    data-testid="codebase-command-list"
                    columns={COMMAND_COLUMNS}
                    rows={commandRows}
                    rowAttrs={(row) => ({
                      "data-command-key": String(row.key ?? ""),
                      "data-found": row.missing === true ? "false" : "true",
                    })}
                    cell={commandCell}
                    cellAttrs={(_row, columnId) =>
                      columnId === "value" ? { "data-column": "line" } : {}}
                    hideHeader
                    columnWidths={COMMAND_WIDTHS}
                    full
                    wrap
                  />
                </div>
              {/if}
            </div>
          </section>
        {/if}

        {#if testingSection !== null}
          <section class="panel codebase-card" data-testid="codebase-card" data-field="testing">
            <div class="panel__header">
              <h2 class="panel__title">Testing</h2>
              {#if !isLeaf(testingSection) && levels !== undefined && levels.confidence !== "unknown"}
                <span class="panel__subtitle">
                  {tiers.length} {tiers.length === 1 ? "level" : "levels"} · {testTotal ?? 0}
                  {(testTotal ?? 0) === 1 ? "test" : "tests"}
                </span>
              {/if}
            </div>
            <div class="panel__body">
              {#if isLeaf(testingSection)}
                <p class="empty">{unknownText(testingSection)}</p>
              {:else if levels === undefined}
                <p class="empty">No test levels were detected.</p>
              {:else if levels.confidence === "unknown"}
                <p class="empty">{unknownText(levels)}</p>
              {:else if tiers.length === 0}
                <p class="empty">
                  {recordedTiers.length === 0
                    ? "No test level was recorded."
                    : "No recorded level carries a test."}
                </p>
              {:else}
                <div class="codebase-stats" data-testid="codebase-test-summary">
                  <div class="codebase-stat">
                    <span class="codebase-stat__value">{testTotal ?? 0}</span>
                    <span class="codebase-stat__label">
                      {(testTotal ?? 0) === 1 ? "test" : "tests"}
                    </span>
                  </div>
                </div>
                <DataTable
                  data-testid="codebase-pyramid"
                  columns={LEVEL_COLUMNS}
                  rows={levelRows}
                  rowAttrs={(row) => ({ "data-level": String(row.rawLevel ?? "") })}
                  cell={levelCell}
                  full
                  wrap
                />
              {/if}
            </div>
          </section>
        {/if}

        {#if hasQualityGates}
          <section
            class="panel codebase-card"
            data-testid="codebase-card"
            data-field="quality-gates"
          >
            <div class="panel__header">
              <h2 class="panel__title">Quality gates</h2>
            </div>
            <div class="panel__body">
              {#if qualityGatesLeaf === undefined}
                <p class="empty">No quality gate was recorded.</p>
              {:else if qualityGatesLeaf.confidence === "unknown"}
                <p class="empty">{unknownText(qualityGatesLeaf)}</p>
              {:else}
                <DataTable
                  data-testid="codebase-quality-gates"
                  columns={QUALITY_GATE_COLUMNS}
                  rows={qualityGateRows}
                  rowAttrs={(row) => ({ "data-gate": String(row.gate ?? "") })}
                  cell={qualityGateCell}
                  hideHeader
                  columnWidths={QUALITY_GATE_WIDTHS}
                  full
                  wrap
                />
              {/if}
            </div>
          </section>
        {/if}

        {#if hasArchitecture}
          <section class="panel codebase-card" data-testid="codebase-card" data-field="architecture">
            <div class="panel__header">
              <h2 class="panel__title">Bounded contexts</h2>
              {#if contextRows.length > 0}
                <span class="panel__subtitle">
                  {contextRows.length}
                  {contextRows.length === 1 ? "context" : "contexts"}
                </span>
              {/if}
            </div>
            <div class="panel__body">
              {#if contextRows.length > 0}
                <ul class="codebase-contexts" data-testid="codebase-contexts">
                  {#each contextRows as context, index (index)}
                    <li class="codebase-context" data-context={context.name}>
                      <div class="codebase-context__head">
                        <span class="codebase-context__name">{context.name}</span>
                      </div>
                      {#if context.responsibility.length > 0}
                        <p class="codebase-context__responsibility">{context.responsibility}</p>
                      {/if}
                      {#if context.entryPoints.length > 0}
                        <div class="codebase-context__entries">
                          <span class="codebase-context__label">Entry points</span>
                          {@render pathChips(context.entryPoints)}
                        </div>
                      {/if}
                    </li>
                  {/each}
                </ul>
              {:else if contextsLeaf !== undefined && contextsLeaf.confidence === "unknown"}
                <p class="empty">{unknownText(contextsLeaf)}</p>
              {:else}
                <p class="empty">No bounded context was detected.</p>
              {/if}
            </div>
          </section>
        {/if}
      </div>
    </div>
  {:else if !codebase.hasArtifacts}
    <section class="panel codebase-empty" data-testid="codebase-empty">
      <div class="codebase-empty__body">
        <div class="codebase-empty__copy">
          <h2>No project sheet yet</h2>
          <p>
            One Codebase run reads the repository without running its commands. It writes a
            project sheet and one UbiLang glossary per bounded context under
            <code>.omp/codebase/</code>, and {SKILL_TABS.length} project-specific Agent Skills
            under <code>.omp/skills/</code>.
          </p>
          <p class="muted">
            A field the crawl cannot ground is recorded as unknown instead of guessed. Nothing
            outside those two directories is written, and switching views or closing the browser
            never starts a run.
          </p>
        </div>
        <ul class="codebase-writes">
          <li>
            <code>.omp/codebase/</code>
            <span>Project sheet, one UbiLang glossary per bounded context, and warnings</span>
          </li>
          <li>
            <code>.omp/skills/</code>
            <span>One generated Agent Skill per Codebase skill page</span>
          </li>
        </ul>
      </div>
    </section>
  {/if}
</div>
