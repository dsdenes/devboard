<script lang="ts">
  import { flow } from "../flow.svelte";
  import { isHttpUrl } from "../flow-presentation";
  import CommandButton from "./CommandButton.svelte";
  import type { FlowPr } from "../types";

  const rows = $derived(flow.pullRequests);

  type Verdict = "ready" | "blocked" | "pending";

  function verdict(): Verdict {
    if (rows.length === 0) return "pending";
    if (
      rows.some(
        (pr) =>
          pr.mergeable === "conflicting" ||
          pr.checks === "failed" ||
          pr.state === "closed",
      )
    ) {
      return "blocked";
    }
    if (rows.every((pr) => pr.mergeable === "mergeable" && pr.checks === "passed")) {
      return "ready";
    }
    return "pending";
  }

  const overall = $derived(verdict());
  const blocking = $derived(
    rows.find(
      (pr) => pr.mergeable === "conflicting" || pr.checks === "failed" || pr.state === "closed",
    ) ?? null,
  );
  const waiting = $derived(
    rows.find(
      (pr) =>
        pr.mergeable !== "mergeable" || (pr.checks !== "passed" && pr.checks !== "failed"),
    ) ?? null,
  );

  function badgeTone(pr: FlowPr): "success" | "error" | "warning" {
    if (pr.checks === "passed") return "success";
    if (pr.checks === "failed" || pr.mergeable === "conflicting") return "error";
    return "warning";
  }

  function badgeLabel(pr: FlowPr): string {
    if (pr.checks === "passed") return "checks passed";
    if (pr.checks === "failed") return "checks failed";
    if (pr.mergeable === "conflicting") return "conflicting";
    if (pr.checks === "none") return "no checks";
    return "checks pending";
  }

  function names(pr: FlowPr): string {
    const failing = pr.failingChecks ?? [];
    const pending = pr.pendingChecks ?? [];
    const parts = [...failing, ...pending];
    if (parts.length === 0) {
      if (pr.checks === "none") return "No checks reported.";
      return "No failing or pending checks.";
    }
    return parts.join(", ");
  }
</script>

<div class="flow-readiness" data-testid="flow-readiness" data-verdict={overall}>
  <section class="panel" data-testid="flow-readiness-verdict">
    <div class="panel__header">
      <h2 class="panel__title">Merge readiness</h2>
      <span class="badge" data-tone={overall === "ready" ? "success" : overall === "blocked" ? "error" : "warning"}>
        {overall}
      </span>
    </div>
    <div class="panel__body">
      {#if overall === "ready"}
        <p data-testid="flow-readiness-summary">Every pull request in the stack is mergeable and its checks passed.</p>
      {:else if overall === "blocked" && blocking !== null}
        <p data-testid="flow-readiness-summary">
          Blocked by #{blocking.number}
          {blocking.title === "" ? "" : ` ${blocking.title}`}.
        </p>
      {:else if waiting !== null}
        <p data-testid="flow-readiness-summary">
          Waiting on #{waiting.number}
          {waiting.title === "" ? "" : ` ${waiting.title}`}.
        </p>
      {:else}
        <p data-testid="flow-readiness-summary">No pull request has been recorded yet.</p>
      {/if}
    </div>
  </section>

  <section class="panel" data-testid="flow-readiness-rows">
    <div class="panel__header">
      <h2 class="panel__title">Stack</h2>
      <span class="muted">{rows.length} pull request{rows.length === 1 ? "" : "s"}</span>
    </div>
    <div class="panel__body panel__body--flush">
      {#each rows as pr (pr.number)}
        <div class="flow-readiness-row sidebar-item" data-testid="flow-readiness-row" data-number={pr.number}>
          <div class="flow-readiness-row__header">
            <span class="mono">#{pr.number}</span>
            <span class="sidebar-item__label">{pr.title ?? ""}</span>
            <span class="badge" data-tone={badgeTone(pr)} data-testid="flow-pr-ci">
              {badgeLabel(pr)}
            </span>
          </div>
          <div class="flow-readiness-row__meta">
            <span class="muted">State</span><span data-testid="flow-pr-state">{pr.state}</span>
            <span class="muted">Mergeability</span><span>{pr.mergeable ?? "unknown"}</span>
            <span class="muted">Checks</span><span data-testid="flow-pr-checks">{names(pr)}</span>
            {#if isHttpUrl(pr.url)}
              <a href={pr.url} target="_blank" rel="noopener noreferrer">#{pr.number}</a>
            {/if}
          </div>
          <div class="row-sm" style="justify-content: flex-end;">
            <CommandButton
              variant="default"
              label={`Merge #${pr.number}`}
              evidence={() => flow.pullRequests.find((row) => row.number === pr.number)}
              command={() => flow.mergePr(pr.number)}
              data-command={`flow.pr.merge.${pr.number}`}
              data-testid={`merge-flow-pr-${pr.number}`}
              disabled={flow.mergeDisabledFor(pr)}
            >
              Merge
            </CommandButton>
          </div>
        </div>
      {:else}
        <p class="empty">No pull request has been recorded yet.</p>
      {/each}
    </div>
  </section>
</div>
