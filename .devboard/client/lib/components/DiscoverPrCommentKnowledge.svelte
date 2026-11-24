<script lang="ts">
  import { relativeTime } from "../discover-format";
  import { discover } from "../discover.svelte";
  import PageHeader from "./ui/page-header.svelte";

  const knowledge = $derived(discover.prKnowledge);
  const readError = $derived(discover.noticeError);
  const freshness = $derived(knowledge?.freshness ?? null);
  const discoveredLabel = $derived(
    freshness === null ? "" : relativeTime(freshness.discoveredAt),
  );
  const sections = $derived(
    knowledge === null
      ? []
      : [
          { heading: "Rules", facts: knowledge.rules },
          { heading: "Pitfalls", facts: knowledge.pitfalls },
          { heading: "Open", facts: knowledge.open },
        ].filter((section) => section.facts.length > 0),
  );

  function rangeText(): string {
    if (knowledge === null) return "";
    if (knowledge.reviewedRange === null) return "no pull request";
    return `#${knowledge.reviewedRange.from}–#${knowledge.reviewedRange.to}`;
  }

  function selectionText(): string {
    if (knowledge === null) return "";
    return knowledge.selection.kind === "all"
      ? "all pull requests"
      : `the newest ${knowledge.selection.count} pull ${
          knowledge.selection.count === 1 ? "request" : "requests"
        }`;
  }
</script>

<div
  class="scroll-column discover-page"
  data-testid="discover-panel"
  data-tab="pr-comment-knowledge"
  data-pr-knowledge="true"
  aria-label="Discover PR comment knowledge"
>
  <div data-testid="discover-pr-knowledge">
    <PageHeader
      flat
      titleWrap
      title="PR Comment Knowledge"
      subtitle="Durable rules and pitfalls learned from human pull-request comments."
      testid="discover-pr-knowledge-header"
    >
      {#snippet actions()}
        {#if freshness !== null}
          <span class="muted" data-testid="discover-freshness" title={freshness.discoveredAt}>
            {discoveredLabel}
          </span>
        {/if}
      {/snippet}
    </PageHeader>

    {#if knowledge === null}
      <section class="panel">
        <div class="panel__body">
          {#if readError !== null}
            <p class="message" data-severity="error" data-testid="discover-pr-knowledge-error">
              {readError}
            </p>
          {:else}
            <p class="empty" data-testid="discover-pr-knowledge-empty">
              No PR comment knowledge is published. Choose how many pull requests to read beside
              Start, then start the agent.
            </p>
          {/if}
        </div>
      </section>
    {:else}
      <section class="panel discover-card" data-testid="discover-pr-knowledge-range">
        <div class="panel__header">
          <h2 class="panel__title">Reviewed</h2>
          <span class="panel__subtitle">{rangeText()}</span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="selection">
              <dt>Requested</dt>
              <dd>{selectionText()}</dd>
            </div>
            <div class="discover-fact" data-fact="processed">
              <dt>Processed pull requests</dt>
              <dd>
                {knowledge.processed.length}
                <span class="muted">
                  ({knowledge.processed.map((number) => `#${number}`).join(", ")})
                </span>
              </dd>
            </div>
            <div class="discover-fact" data-fact="range">
              <dt>Reviewed range</dt>
              <dd>{rangeText()}</dd>
            </div>
          </dl>
        </div>
      </section>

      {#each sections as section (section.heading)}
        <section
          class="panel discover-card"
          data-testid="discover-pr-knowledge-section"
          data-section={section.heading.toLowerCase()}
          aria-label={section.heading}
        >
          <div class="panel__header">
            <h2 class="panel__title">{section.heading}</h2>
            <span class="panel__subtitle">
              {section.facts.length} {section.facts.length === 1 ? "fact" : "facts"}
            </span>
          </div>
          <div class="panel__body">
            <ul class="discover-contribution-list">
              {#each section.facts as fact, index (index)}
                <li>{fact}</li>
              {/each}
            </ul>
          </div>
        </section>
      {/each}
    {/if}
  </div>
</div>
