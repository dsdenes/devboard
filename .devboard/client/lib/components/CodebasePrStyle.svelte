<script lang="ts">
  import { relativeTime } from "../relative-time";
  import { codebase } from "../codebase.svelte";
  import type { PrStyleDistribution } from "../types";
  import PageHeader from "./ui/page-header.svelte";

  const profile = $derived(codebase.prStyle);
  const readError = $derived(codebase.noticeError);
  const facts = $derived(profile?.facts ?? null);
  const freshness = $derived(profile?.freshness ?? null);
  const discoveredLabel = $derived(
    freshness === null ? "" : relativeTime(freshness.discoveredAt),
  );

  /** One reading of the sample, so the page states its scope once at the top. */
  const pageSubtitle = $derived(
    facts === null
      ? "The deterministic analyzer's measured pull-request style for this repository."
      : `Measured from ${facts.sample.count} merged pull ${
          facts.sample.count === 1 ? "request" : "requests"
        }${facts.window === null ? "" : `, ${day(facts.window.from)} → ${day(facts.window.to)}`}.`,
  );

  /** The four measured distributions, ordered from the most to the least used. */
  const distributions = $derived(
    facts === null
      ? []
      : [
          { key: "lines", label: "Changed lines", dist: facts.size.lines },
          { key: "files", label: "Changed files", dist: facts.size.files },
          { key: "additions", label: "Additions", dist: facts.size.additions },
          { key: "deletions", label: "Deletions", dist: facts.size.deletions },
        ],
  );

  const branchShare = $derived(
    facts === null || facts.branch.of <= 0
      ? 0
      : Math.round((facts.branch.withWorkItem / facts.branch.of) * 100),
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

  /** A value's place on a 0–max track, clamped to the track it rides on. */
  function percent(value: number | null, max: number | null): number | null {
    if (
      value === null ||
      max === null ||
      !Number.isFinite(value) ||
      !Number.isFinite(max) ||
      max <= 0
    ) {
      return null;
    }
    return Math.min(100, Math.max(0, (value / max) * 100));
  }

  function shareWidth(value: number): number {
    return Math.min(100, Math.max(0, value * 100));
  }

  function day(value: string | null | undefined): string {
    if (typeof value !== "string" || value.length < 10) return "n/a";
    return value.slice(0, 10);
  }
</script>

<div
  class="scroll-column codebase-page"
  data-testid="codebase-panel"
  data-tab="pr-style"
  data-pr-style="true"
  aria-label="Codebase PR style"
>
  <div class="codebase-pr-style" data-testid="codebase-pr-style">
    <PageHeader
      flat
      titleWrap
      title="PR Style"
      subtitle={pageSubtitle}
      testid="codebase-pr-style-header"
    >
      {#snippet actions()}
        {#if freshness !== null}
          <span class="muted" data-testid="codebase-freshness" title={freshness.discoveredAt}>
            {discoveredLabel}
          </span>
        {/if}
      {/snippet}
    </PageHeader>

    {#if facts?.degraded}
      <p class="message" data-severity="warning" data-testid="codebase-pr-style-degraded">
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
            <p class="message" data-severity="error" data-testid="codebase-pr-style-error">
              {readError}
            </p>
          {:else}
            <p class="empty" data-testid="codebase-pr-style-empty">
              No PR style profile is published. Start the PR Style agent to measure the merged pull
              requests with the deterministic analyzer.
            </p>
          {/if}
        </div>
      </section>
    {:else}
      <div class="codebase-sheet codebase-pr-style__sheet">
        <div class="codebase-rail">
          <section class="panel codebase-card" data-testid="codebase-pr-style-sample">
            <div class="panel__header">
              <h2 class="panel__title">Sample</h2>
            </div>
            <div class="panel__body">
              <dl class="codebase-facts">
                <div class="codebase-fact" data-fact="repository">
                  <dt>Repository</dt>
                  <dd><code class="code-chip">{facts.project}</code></dd>
                </div>
                <div class="codebase-fact" data-fact="source">
                  <dt>Source</dt>
                  <dd>{facts.forge} on <code class="code-chip">{facts.host}</code></dd>
                </div>
                <div class="codebase-fact" data-fact="selection">
                  <dt>Selection</dt>
                  <dd>{facts.selection}</dd>
                </div>
                <div class="codebase-fact" data-fact="primary">
                  <dt>Primary sample</dt>
                  <dd>
                    {facts.sample.primary} of {facts.sample.count} non-automation pull requests
                  </dd>
                </div>
                <div class="codebase-fact" data-fact="automation">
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

          <section class="panel codebase-card" data-testid="codebase-pr-style-branch">
            <div class="panel__header">
              <h2 class="panel__title">Branch</h2>
              <span class="panel__subtitle">
                {facts.branch.withWorkItem} of {facts.branch.of} carry a work-item number
              </span>
            </div>
            <div class="panel__body">
              <div class="codebase-score" data-testid="codebase-pr-style-branch-coverage">
                <span class="codebase-score__value">{branchShare}%</span>
                <span class="codebase-score__track" aria-hidden="true">
                  <span class="codebase-score__fill" style={`width: ${branchShare}%`}></span>
                </span>
              </div>
              <div class="codebase-subblock">
                <h3 class="codebase-subblock__title">Prefixes</h3>
                {#if facts.branch.prefixes.length === 0}
                  <p class="empty">
                    No <code class="code-chip">&lt;prefix&gt;/</code> branch names observed.
                  </p>
                {:else}
                  <p class="codebase-chips">
                    {#each facts.branch.prefixes as prefix (prefix.prefix)}
                      <span class="code-chip">{prefix.prefix}/ {prefix.count}</span>
                    {/each}
                  </p>
                {/if}
              </div>
            </div>
          </section>
        </div>

        <div class="codebase-col">
          <section class="panel codebase-card" data-testid="codebase-pr-style-size">
            <div class="panel__header">
              <h2 class="panel__title">Size</h2>
              <span class="panel__subtitle">
                {facts.size.counted} measured · ceiling {number(facts.size.ceilingLines)} lines · {number(
                  facts.size.ceilingFiles,
                )} files
              </span>
            </div>
            <div class="panel__body">
              <div class="codebase-distributions">
                {#each distributions as row (row.key)}
                  {@const scale = row.dist.p90 ?? row.dist.max}
                  {@const low = percent(row.dist.p25, scale)}
                  {@const high = percent(row.dist.p75, scale)}
                  {@const mid = percent(row.dist.p50, scale)}
                  <div class="codebase-dist" data-distribution={row.key}>
                    <div class="codebase-dist__head">
                      <span class="codebase-dist__label">{row.label}</span>
                      <span class="codebase-dist__median">
                        {number(row.dist.p50, 1)}
                        <span class="muted">median</span>
                      </span>
                    </div>
                    {#if low !== null && high !== null}
                      <div class="codebase-dist__track" aria-hidden="true">
                        <span
                          class="codebase-dist__band"
                          style={`left: ${low}%; width: ${high - low}%`}
                        ></span>
                        {#if mid !== null}
                          <span class="codebase-dist__tick" style={`left: ${mid}%`}></span>
                        {/if}
                      </div>
                    {:else}
                      <div class="codebase-dist__track codebase-dist__track--empty" aria-hidden="true"></div>
                    {/if}
                    <div class="codebase-dist__scale">
                      <span>p25 {number(row.dist.p25, 1)}</span>
                      <span>p75 {number(row.dist.p75, 1)}</span>
                      <span>p90 {number(row.dist.p90, 1)}</span>
                      <span>max {number(row.dist.max, 1)}</span>
                    </div>
                  </div>
                {/each}
              </div>

              <div class="codebase-subblock">
                <h3 class="codebase-subblock__title">Size bands</h3>
                {#if facts.size.bands.length === 0}
                  <p class="empty">No size bands were measured.</p>
                {:else}
                  {#each facts.size.bands as band (band.label)}
                    <div class="codebase-band" data-band={band.label}>
                      <span class="codebase-band__label">{band.label}</span>
                      <span class="codebase-band__track" aria-hidden="true">
                        <span
                          class="codebase-band__fill"
                          style={`width: ${shareWidth(band.share)}%`}
                        ></span>
                      </span>
                      <span class="codebase-band__value">
                        {band.count} <span class="muted">{share(band.share)}</span>
                      </span>
                    </div>
                  {/each}
                {/if}
              </div>
            </div>
          </section>

          <section class="panel codebase-card" data-testid="codebase-pr-style-title">
            <div class="panel__header">
              <h2 class="panel__title">Title</h2>
              <span class="panel__subtitle">
                {facts.title.conventional} of {facts.title.of} conventional
              </span>
            </div>
            <div class="panel__body">
              <dl class="codebase-facts">
                <div class="codebase-fact" data-fact="dominant">
                  <dt>Dominant type</dt>
                  <dd>
                    {#if facts.title.dominantType === null}
                      <span class="muted">No Conventional Commit prefix observed.</span>
                    {:else}
                      <code class="code-chip">{facts.title.dominantType}</code>
                    {/if}
                  </dd>
                </div>
                <div class="codebase-fact" data-fact="length">
                  <dt>Median title</dt>
                  <dd>{number(facts.title.medianChars, 1)} characters</dd>
                </div>
              </dl>

              <div class="codebase-subblock">
                <h3 class="codebase-subblock__title">Types</h3>
                {#if facts.title.types.length === 0}
                  <p class="empty">No title type was recorded.</p>
                {:else}
                  {#each facts.title.types as type (type.type)}
                    <div class="codebase-band" data-type={type.type}>
                      <span class="codebase-band__label">
                        <code class="code-chip">{type.type}</code>
                      </span>
                      <span class="codebase-band__track" aria-hidden="true">
                        <span
                          class="codebase-band__fill"
                          style={`width: ${shareWidth(type.share)}%`}
                        ></span>
                      </span>
                      <span class="codebase-band__value">
                        {type.count} <span class="muted">{share(type.share)}</span>
                      </span>
                    </div>
                  {/each}
                {/if}
              </div>

              <div class="codebase-subblock">
                <h3 class="codebase-subblock__title">Scopes</h3>
                {#if facts.title.scopes.length === 0}
                  <p class="empty">None recorded.</p>
                {:else}
                  <p class="codebase-chips">
                    {#each facts.title.scopes as scope (scope.scope)}
                      <span class="code-chip">{scope.scope} {scope.count}</span>
                    {/each}
                  </p>
                {/if}
              </div>
            </div>
          </section>

          <section class="panel codebase-card" data-testid="codebase-pr-style-description">
            <div class="panel__header">
              <h2 class="panel__title">Description</h2>
              <span class="panel__subtitle">
                {facts.description.withBody} with body · {facts.description.empty} empty
              </span>
            </div>
            <div class="panel__body">
              <div class="codebase-stats">
                <div class="codebase-stat">
                  <span class="codebase-stat__value">{number(facts.description.medianLines, 1)}</span>
                  <span class="codebase-stat__label">median lines</span>
                </div>
                <div class="codebase-stat">
                  <span class="codebase-stat__value">{number(facts.description.medianChars, 1)}</span>
                  <span class="codebase-stat__label">median characters</span>
                </div>
              </div>

              <div class="codebase-pr-style__pairs">
                <div class="codebase-subblock">
                  <h3 class="codebase-subblock__title">Openers</h3>
                  {#if facts.description.openers.length === 0}
                    <p class="empty">None recorded.</p>
                  {:else}
                    <ul class="codebase-count-list">
                      {#each facts.description.openers as opener (opener.kind)}
                        <li>
                          <span>{opener.kind}</span>
                          <span class="codebase-count-list__value">{opener.count}</span>
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </div>

                <div class="codebase-subblock">
                  <h3 class="codebase-subblock__title">Headings</h3>
                  {#if facts.description.headings.length === 0}
                    <p class="empty">No headings in the sampled descriptions.</p>
                  {:else}
                    <ul class="codebase-count-list">
                      {#each facts.description.headings as heading (heading.heading)}
                        <li>
                          <span>{heading.heading}</span>
                          <span class="codebase-count-list__value">{heading.count}</span>
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </div>
              </div>
            </div>
          </section>
        </div>
      </div>

      <section
        class="panel codebase-card codebase-pr-style__exemplars"
        data-testid="codebase-pr-style-exemplars"
      >
        <div class="panel__header">
          <h2 class="panel__title">Exemplars</h2>
          <span class="panel__subtitle">
            {facts.exemplars.length} quoted verbatim from merged pull requests
          </span>
        </div>
        <div class="panel__body">
          {#if facts.exemplars.length === 0}
            <p class="empty">No merged description was available to quote.</p>
          {:else}
            {#each facts.exemplars as exemplar (exemplar.number)}
              <blockquote class="codebase-exemplar" data-testid="codebase-pr-style-exemplar">
                <p class="codebase-exemplar__title">
                  <span class="codebase-exemplar__number">#{exemplar.number}</span>
                  {exemplar.title}
                </p>
                <pre class="codebase-exemplar__body mono">{exemplar.body}</pre>
              </blockquote>
            {/each}
          {/if}
        </div>
      </section>
    {/if}
  </div>
</div>
