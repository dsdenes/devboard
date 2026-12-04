<script lang="ts">
  import { conceptTitle, contextTitle } from "../codebase-glossary";
  import { labelText } from "../codebase-format";
  import { codebase } from "../codebase.svelte";
  import { glossaryView } from "../codebase-glossary-view.svelte";
  import type { Glossary } from "../types";
  import DataTable from "./DataTable.svelte";
  import Button from "./ui/button.svelte";
  import Input from "./ui/input.svelte";
  import PageHeader from "./ui/page-header.svelte";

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

  const totalTerms = $derived(
    codebase.contexts.reduce(
      (total, context) =>
        total + context.concepts.filter((concept) => concept.status !== "invalidated").length,
      0,
    ),
  );
  /** Every recorded term, the rejected ones included: the subtitle's denominator. */
  const recordedTerms = $derived(
    codebase.contexts.reduce(
      (total, context) => total + (Array.isArray(context.concepts) ? context.concepts.length : 0),
      0,
    ),
  );
  /** The recorded terms a crawl decision rejected; no filter can bring one back. */
  const invalidatedTerms = $derived(recordedTerms - totalTerms);
  /** The mirrored contexts the glossary view's search and floor leave listed. */
  const filteredContexts = $derived(
    glossaryView.filteredContexts(codebase.contexts, codebase.glossarySignificance),
  );
  const visibleTerms = $derived(
    filteredContexts.reduce((total, context) => total + context.concepts.length, 0),
  );
  /** The glossary's identity line: the term count and the filter it reflects. */
  const glossarySubtitle = $derived(
    `${visibleTerms} of ${totalTerms} terms ${
      codebase.glossaryHasScores && glossaryView.significantOnly
        ? `at or above a significance floor of ${glossaryView.threshold}`
        : codebase.glossaryHasScores
          ? "with no significance floor applied"
          : "with no significance scores published"
    } across ${codebase.contexts.length} ${
      codebase.contexts.length === 1 ? "bounded context" : "bounded contexts"
    }.`,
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
      .map((concept) => codebase.significanceFor(context.boundedContext, concept.id)?.score)
      .filter((score): score is number => score !== undefined);
    if (scores.length === 0) return "";
    const low = Math.min(...scores);
    const high = Math.max(...scores);
    return low === high ? `${high}` : `${low}–${high}`;
  }
</script>

{#snippet glossaryCell(row: Record<string, unknown>, columnId: string)}
  {#if columnId === "title"}
    <strong class="codebase-term__name">{String(row.title ?? "")}</strong>
  {:else if columnId === "significance"}
    {#if typeof row.significance === "number"}
      <span class="codebase-score" title={String(row.significanceReason ?? "")}>
        <span class="codebase-score__value">{row.significance}</span>
        <span class="codebase-score__track" aria-hidden="true">
          <span class="codebase-score__fill" style:width={`${row.significance}%`}></span>
        </span>
      </span>
    {:else}
      <span class="muted">—</span>
    {/if}
  {:else if columnId === "definition"}
    <span class="codebase-term__body">
      <span class="codebase-term__definition">{String(row.definition ?? "")}</span>
      {#if Array.isArray(row.examples) && row.examples.length > 0}
        {@const examples = row.examples as string[]}
        {@const shown = examples.slice(0, EXAMPLE_CHIPS)}
        <span class="codebase-examples">
          {#each shown as example (example)}
            <code class="code-chip">{example}</code>
          {/each}
          {#if examples.length > shown.length}
            <span
              class="codebase-examples__more"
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

<div
  class="scroll-column codebase-page codebase-glossary"
  data-testid="codebase-panel"
  data-tab="glossary"
  aria-label="Codebase glossary"
>
  <PageHeader flat titleWrap wideActions title="Glossary" subtitle={glossarySubtitle}>
    {#snippet actions()}
      <div class="codebase-glossary-controls">
        <Input
          id="codebase-glossary-search"
          class="codebase-search"
          type="search"
          value={glossaryView.search}
          oninput={(event) => glossaryView.setSearch(event.currentTarget.value)}
          placeholder="Search terms"
          aria-label="Search glossary terms"
          data-testid="codebase-glossary-search"
        />
        <div class="codebase-glossary-filters">
          <label class="codebase-toggle">
            <input
              type="checkbox"
              checked={glossaryView.significantOnly}
              disabled={!codebase.glossaryHasScores}
              aria-label="Significant only"
              data-testid="codebase-glossary-significant"
              onchange={(event) => glossaryView.setSignificantOnly(event.currentTarget.checked)}
            />
            <span class="codebase-toggle__track" aria-hidden="true"></span>
            <span class="codebase-toggle__label">Significant only</span>
          </label>
          <span class="codebase-glossary-divider" aria-hidden="true"></span>
          <label class="codebase-floor">
            <span class="codebase-floor__label">Floor</span>
            <input
              class="codebase-floor__input"
              type="range"
              min="0"
              max="100"
              step="1"
              value={glossaryView.threshold}
              disabled={!codebase.glossaryHasScores || !glossaryView.significantOnly}
              aria-label="Significance floor a term needs to be listed"
              data-testid="codebase-glossary-threshold"
              oninput={(event) => glossaryView.setThreshold(event.currentTarget.valueAsNumber)}
            />
            <output class="codebase-floor__value">≥ {glossaryView.threshold}</output>
          </label>
        </div>
      </div>
    {/snippet}
  </PageHeader>

  {#if codebase.contexts.length === 0}
    <section class="panel">
      <div class="panel__body">
        <p class="empty" data-testid="codebase-glossary-unpublished">
          No glossary is published. Start the Glossary Agent to collect one.
        </p>
      </div>
    </section>
  {:else if totalTerms === 0 && invalidatedTerms > 0}
    <section class="panel codebase-filter-empty" data-testid="codebase-glossary-invalidated">
      <div class="panel__body codebase-filter-empty__body">
        <p class="empty">
          Every recorded term was invalidated. The glossary is published with no active term
          left, and no search or significance filter can restore one.
        </p>
      </div>
    </section>
  {:else if totalTerms === 0}
    <section class="panel">
      <div class="panel__body">
        <p class="empty" data-testid="codebase-glossary-termless">
          No term is recorded in the published glossary.
        </p>
      </div>
    </section>
  {:else if filteredContexts.length === 0}
    <section class="panel codebase-filter-empty" data-testid="codebase-glossary-empty">
      <div class="panel__body codebase-filter-empty__body">
        <p class="empty">
          No term matches the current search and significance filter. The glossary is published;
          only this view is filtered.
        </p>
        <Button variant="outline" onclick={clearGlossaryFilters}>Clear filters</Button>
      </div>
    </section>
  {:else}
    <div class="codebase-glossary__list">
      {#each filteredContexts as context (context.boundedContext)}
        <section
          class="panel codebase-card"
          data-testid="codebase-context"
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
                const usage = codebase.usageFor(context.boundedContext, concept.id);
                const score = codebase.significanceFor(context.boundedContext, concept.id);
                return {
                  ...concept,
                  title: conceptTitle(concept),
                  definition: labelText(concept.definitions) || "No definition recorded.",
                  significance: score?.score ?? null,
                  significanceReason: score?.reason ?? "",
                  examples: usage.examples,
                };
              })}
              rowTestId="codebase-term"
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
