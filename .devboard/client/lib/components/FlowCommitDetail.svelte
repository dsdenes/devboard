<script lang="ts">
  import { outputTail } from "../flow-presentation";
  import { verificationTone } from "../status-tone";
  import type { FlowCheckpoint } from "../types";
  import FlowDiff from "./FlowDiff.svelte";

  interface Props {
    checkpoint: FlowCheckpoint;
  }

  let { checkpoint }: Props = $props();

  const ciLink = $derived(checkpoint.ciUrl || checkpoint.checksUrl || "");
  const directRun = $derived((checkpoint.ciUrl ?? "").length > 0);
  const localCheck = $derived(checkpoint.command ?? "");
  const localOutput = $derived(checkpoint.output ?? "");
  const statusNote = $derived.by(() => {
    if (checkpoint.verification === "passed") {
      return "The recorded result is passed.";
    }
    if (checkpoint.verification === "failed") {
      return "The recorded result is failed; the agent addresses it before treating the goal as met.";
    }
    return "No verification was run for this commit.";
  });
</script>

<div class="scroll-column">
  <section class="panel" data-testid="flow-checkpoint">
    <div class="panel__header">
      <h2 class="panel__title">Commit</h2>
      <span class="mono muted">{checkpoint.commit}</span>
    </div>
    <div class="panel__body stack-sm">
      <dl class="kv-grid">
        <dt>Message</dt><dd>{checkpoint.summary}</dd>
        <dt>Time</dt><dd class="mono">{checkpoint.timestamp}</dd>
        <dt>Forge</dt>
        <dd>
          {#if checkpoint.commitUrl}
            <a
              href={checkpoint.commitUrl}
              target="_blank"
              rel="noopener noreferrer"
              data-testid="flow-checkpoint-commit-link"
            >
              View this commit on the forge
            </a>
          {:else}
            <span class="muted">Available after the branch is pushed.</span>
          {/if}
        </dd>
      </dl>
      <p class="muted" data-testid="flow-checkpoint-purpose">
        A commit is one coherent unit of work on the session branch. The implementation agent
        committed it, ran the command below in its worktree, and recorded the result before moving
        on. That is a deterministic command result: not an LLM review and not a CI gateway.
      </p>
    </div>
  </section>

  <section class="panel flow-commit-changes" data-testid="flow-commit-changes">
    <div class="panel__header">
      <h2 class="panel__title">Changed files</h2>
      <span class="muted" data-testid="flow-commit-changes-count">
        {checkpoint.files.length} {checkpoint.files.length === 1 ? "file" : "files"}
      </span>
    </div>
    <div class="panel__body panel__body--flush">
      {#if checkpoint.files.length === 0}
        <p class="empty" data-testid="flow-commit-changes-empty">
          No changed files were recorded for this commit.
        </p>
      {:else}
        <FlowDiff files={checkpoint.files} />
      {/if}
    </div>
  </section>

  <section
    class="panel"
    data-testid="flow-commit-verification"
    data-status={checkpoint.verification}
  >
    <div class="panel__header">
      <h2 class="panel__title">Verification</h2>
      {#if ciLink}
        <a
          href={ciLink}
          target="_blank"
          rel="noopener noreferrer"
          aria-label={directRun
            ? `Open the CI run for commit ${checkpoint.commit}`
            : `Open the checks for commit ${checkpoint.commit}`}
          data-testid="flow-checkpoint-ci"
          data-kind={directRun ? "run" : "checks"}
        >
          <span class="badge" data-tone={verificationTone(checkpoint.verification)}>
            {checkpoint.verification}
          </span>
        </a>
      {:else}
        <span class="badge" data-tone={verificationTone(checkpoint.verification)}>
          {checkpoint.verification}
        </span>
      {/if}
    </div>
    <div class="panel__body stack-xs">
      <p class="muted" data-testid="flow-checkpoint-local-note">
        The local check the implementation agent ran in its worktree. {statusNote}
      </p>
      {#if localCheck}
        <p class="mono" style="margin: 0;" data-testid="flow-checkpoint-command">{localCheck}</p>
      {:else}
        <p class="muted" style="margin: 0;" data-testid="flow-checkpoint-command">
          No command was recorded for this commit.
        </p>
      {/if}
      {#if localOutput}
        <pre class="verification-output" data-testid="flow-checkpoint-output">{outputTail(localOutput)}</pre>
      {/if}
      {#if ciLink}
        <p class="muted" style="margin: 0;" data-testid="flow-checkpoint-ci-note">
          {#if directRun}
            The status opens the CI run the forge reports for this commit.
          {:else}
            The forge reports no CI run for this commit yet; the status opens its checks page.
          {/if}
        </p>
      {:else}
        <p class="muted" style="margin: 0;" data-testid="flow-checkpoint-ci-note">
          No CI link yet; it appears after the branch is pushed.
        </p>
      {/if}
    </div>
  </section>
</div>
