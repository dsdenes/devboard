<script lang="ts">
  import { relativeTime } from "../discover-format";
  import { discover } from "../discover.svelte";
  import type { PrStyleDistribution } from "../types";
  import PageHeader from "./ui/page-header.svelte";

  const profile = $derived(discover.prStyle);
  const readError = $derived(discover.noticeError);
  const facts = $derived(profile?.facts ?? null);
  const freshness = $derived(profile?.freshness ?? null);
  const discoveredLabel = $derived(
    freshness === null ? "" : relativeTime(freshness.discoveredAt),
  );

  function number(value: number | null, digits = 0): string {
    if (value === null || !Number.isFinite(value)) return "n/a";
    return value.toLocaleString(undefined, {
      minimumFractionDigits: 0,
      maximumFractionDigits: digits,
    });
  }

  function share(value: number): string {
    return `${Math.round(value * 1000) / 10}%`;
  }

  function spread(distribution: PrStyleDistribution): string {
    return `median ${number(distribution.p50, 1)} · p25 ${number(
      distribution.p25,
      1,
    )} · p75 ${number(distribution.p75, 1)} · p90 ${number(
      distribution.p90,
      1,
    )} · max ${number(distribution.max, 1)}`;
  }

  function day(value: string | null | undefined): string {
    if (typeof value !== "string" || value.length < 10) return "n/a";
    return value.slice(0, 10);
  }
</script>

<div
  class="scroll-column discover-page"
  data-testid="discover-panel"
  data-tab="pr-style"
  data-pr-style="true"
  aria-label="Discover PR style"
>
  <div data-testid="discover-pr-style">
    <PageHeader
      flat
      titleWrap
      title="PR Style"
      subtitle="The deterministic analyzer's measured pull-request style for this repository."
      testid="discover-pr-style-header"
    >
      {#snippet actions()}
        {#if freshness !== null}
          <span class="muted" data-testid="discover-freshness" title={freshness.discoveredAt}>
            {discoveredLabel}
          </span>
        {/if}
      {/snippet}
    </PageHeader>

    {#if facts?.degraded}
      <p class="message" data-severity="warning" data-testid="discover-pr-style-degraded">
        Degraded profile: the forge sample was unavailable{typeof facts.unavailable === "string" &&
        facts.unavailable.length > 0
          ? ` (${facts.unavailable})`
          : ""}. These facts describe git history only and are not a style or acceptance reference.
      </p>
    {/if}

    {#if profile === null || facts === null}
      <section class="panel">
        <div class="panel__body">
          {#if readError !== null}
            <p class="message" data-severity="error" data-testid="discover-pr-style-error">
              {readError}
            </p>
          {:else}
            <p class="empty" data-testid="discover-pr-style-empty">
              No PR style profile is published. Start the PR Style agent to measure the merged pull
              requests with the deterministic analyzer.
            </p>
          {/if}
        </div>
      </section>
    {:else}
      <section class="panel discover-card" data-testid="discover-pr-style-sample">
        <div class="panel__header">
          <h2 class="panel__title">Sample</h2>
          <span class="panel__subtitle">
            {facts.sample.count} merged pull {facts.sample.count === 1 ? "request" : "requests"}
          </span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="repository">
              <dt>Repository</dt>
              <dd><code class="code-chip">{facts.project}</code></dd>
            </div>
            <div class="discover-fact" data-fact="source">
              <dt>Source</dt>
              <dd>{facts.forge} on <code class="code-chip">{facts.host}</code></dd>
            </div>
            <div class="discover-fact" data-fact="selection">
              <dt>Selection</dt>
              <dd>{facts.selection}</dd>
            </div>
            <div class="discover-fact" data-fact="window">
              <dt>Merged window</dt>
              <dd>
                {#if facts.window === null}
                  <span class="muted">No merge date was available.</span>
                {:else}
                  {day(facts.window.from)} → {day(facts.window.to)}
                {/if}
              </dd>
            </div>
            <div class="discover-fact" data-fact="primary">
              <dt>Primary sample</dt>
              <dd>
                {facts.sample.primary} of {facts.sample.count} non-automation pull requests
              </dd>
            </div>
            <div class="discover-fact" data-fact="automation">
              <dt>Automation excluded</dt>
              <dd>
                {#if facts.sample.automation === 0}
                  <span class="muted">None.</span>
                {:else}
                  {facts.sample.automation}
                  {#each facts.sample.automationFamilies as family (family.family)}
                    <span class="code-chip">{family.family} {family.count}</span>
                  {/each}
                {/if}
              </dd>
            </div>
          </dl>
        </div>
      </section>

      <section class="panel discover-card" data-testid="discover-pr-style-size">
        <div class="panel__header">
          <h2 class="panel__title">Size</h2>
          <span class="panel__subtitle">
            ceiling {number(facts.size.ceilingLines)} lines · {number(facts.size.ceilingFiles)} files
          </span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="lines">
              <dt>Changed lines</dt>
              <dd>{spread(facts.size.lines)}</dd>
            </div>
            <div class="discover-fact" data-fact="files">
              <dt>Changed files</dt>
              <dd>{spread(facts.size.files)}</dd>
            </div>
            <div class="discover-fact" data-fact="additions">
              <dt>Additions</dt>
              <dd>{spread(facts.size.additions)}</dd>
            </div>
            <div class="discover-fact" data-fact="deletions">
              <dt>Deletions</dt>
              <dd>{spread(facts.size.deletions)}</dd>
            </div>
            <div class="discover-fact" data-fact="bands">
              <dt>Size bands</dt>
              <dd>
                <ul class="discover-contribution-list">
                  {#each facts.size.bands as band (band.label)}
                    <li>{band.label}: {band.count} ({share(band.share)})</li>
                  {/each}
                </ul>
              </dd>
            </div>
          </dl>
        </div>
      </section>

      <section class="panel discover-card" data-testid="discover-pr-style-title">
        <div class="panel__header">
          <h2 class="panel__title">Title</h2>
          <span class="panel__subtitle">
            {facts.title.conventional} of {facts.title.of} conventional
          </span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="dominant">
              <dt>Dominant type</dt>
              <dd>
                {#if facts.title.dominantType === null}
                  <span class="muted">No Conventional Commit prefix observed.</span>
                {:else}
                  <code class="code-chip">{facts.title.dominantType}</code>
                {/if}
              </dd>
            </div>
            <div class="discover-fact" data-fact="types">
              <dt>Types</dt>
              <dd>
                <ul class="discover-contribution-list">
                  {#each facts.title.types as type (type.type)}
                    <li>
                      <code class="code-chip">{type.type}</code>: {type.count} ({share(type.share)})
                    </li>
                  {/each}
                </ul>
              </dd>
            </div>
            <div class="discover-fact" data-fact="scopes">
              <dt>Scopes</dt>
              <dd>
                {#if facts.title.scopes.length === 0}
                  <span class="muted">None recorded.</span>
                {:else}
                  {#each facts.title.scopes as scope (scope.scope)}
                    <span class="code-chip">{scope.scope} {scope.count}</span>
                  {/each}
                {/if}
              </dd>
            </div>
            <div class="discover-fact" data-fact="length">
              <dt>Title length</dt>
              <dd>median {number(facts.title.medianChars, 1)} characters</dd>
            </div>
          </dl>
        </div>
      </section>

      <section class="panel discover-card" data-testid="discover-pr-style-description">
        <div class="panel__header">
          <h2 class="panel__title">Description</h2>
          <span class="panel__subtitle">
            {facts.description.withBody} with body · {facts.description.empty} empty
          </span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="length">
              <dt>Length</dt>
              <dd>
                median {number(facts.description.medianLines, 1)} lines · {number(
                  facts.description.medianChars,
                  1,
                )} characters
              </dd>
            </div>
            <div class="discover-fact" data-fact="openers">
              <dt>Openers</dt>
              <dd>
                {#if facts.description.openers.length === 0}
                  <span class="muted">None recorded.</span>
                {:else}
                  <ul class="discover-contribution-list">
                    {#each facts.description.openers as opener (opener.kind)}
                      <li>{opener.kind}: {opener.count}</li>
                    {/each}
                  </ul>
                {/if}
              </dd>
            </div>
            <div class="discover-fact" data-fact="headings">
              <dt>Headings</dt>
              <dd>
                {#if facts.description.headings.length === 0}
                  <span class="muted">No headings in the sampled descriptions.</span>
                {:else}
                  <ul class="discover-contribution-list">
                    {#each facts.description.headings as heading (heading.heading)}
                      <li>{heading.heading}: {heading.count}</li>
                    {/each}
                  </ul>
                {/if}
              </dd>
            </div>
          </dl>
        </div>
      </section>

      <section class="panel discover-card" data-testid="discover-pr-style-branch">
        <div class="panel__header">
          <h2 class="panel__title">Branch</h2>
          <span class="panel__subtitle">
            {facts.branch.withWorkItem} of {facts.branch.of} carry a work-item number
          </span>
        </div>
        <div class="panel__body">
          <dl class="discover-facts">
            <div class="discover-fact" data-fact="prefixes">
              <dt>Prefixes</dt>
              <dd>
                {#if facts.branch.prefixes.length === 0}
                  <span class="muted">
                    No <code class="code-chip">&lt;prefix&gt;/</code> branch names observed.
                  </span>
                {:else}
                  {#each facts.branch.prefixes as prefix (prefix.prefix)}
                    <span class="code-chip">{prefix.prefix}/ {prefix.count}</span>
                  {/each}
                {/if}
              </dd>
            </div>
          </dl>
        </div>
      </section>

      <section class="panel discover-card" data-testid="discover-pr-style-exemplars">
        <div class="panel__header">
          <h2 class="panel__title">Exemplars</h2>
          <span class="panel__subtitle">Quoted verbatim from merged pull requests.</span>
        </div>
        <div class="panel__body">
          {#each facts.exemplars as exemplar (exemplar.number)}
            <blockquote class="discover-exemplar" data-testid="discover-pr-style-exemplar">
              <p class="discover-exemplar__title">PR #{exemplar.number} — {exemplar.title}</p>
              <pre class="discover-exemplar__body mono">{exemplar.body}</pre>
            </blockquote>
          {/each}
        </div>
      </section>
    {/if}
  </div>
</div>
