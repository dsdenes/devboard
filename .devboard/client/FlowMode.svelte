<script lang="ts">
  import { DiffView, DiffModeEnum } from "@git-diff-view/svelte";
  import "@git-diff-view/svelte/styles/diff-view.css";
  import { connection } from "./lib/connection.svelte";
  import { flow } from "./lib/flow.svelte";
  import { isHttpUrl } from "./lib/flow-presentation";
  import { createCommandBusy } from "./lib/command-busy.svelte";
  import { layout } from "./lib/layout.svelte";
  import type { WorkspaceTab } from "./lib/layout.svelte";
  import { verificationTone } from "./lib/status-tone";
  import type { FlowCheckpoint, FlowFile, FlowWidget } from "./lib/types";
  import AgentActivityBar from "./lib/components/AgentActivityBar.svelte";
  import CommandButton from "./lib/components/CommandButton.svelte";
  import CommandNotice from "./lib/components/CommandNotice.svelte";
  import DetailSplit from "./lib/components/DetailSplit.svelte";
  import FlowGoal from "./FlowGoal.svelte";
  import FlowImplementation from "./FlowImplementation.svelte";
  import FlowQuestion from "./lib/components/FlowQuestion.svelte";
  import Button from "./lib/components/ui/button.svelte";

  interface Props {
    tab: WorkspaceTab | null;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  /** The diff layout a file tab opens in and keeps while it stays open. */
  let diffLayout = $state<"unified" | "split">("unified");

  const activeWidget = $derived(tab?.kind === "widget" ? flow.widget(tab.resourceId) : null);
  const focusedFile = $derived(tab?.kind === "file" ? flow.file(tab.resourceId) : null);
  const checkpoint = $derived(
    tab?.kind === "checkpoint" ? flow.checkpoint(tab.resourceId) : null,
  );
  const conversationWidget = $derived(
    flow.conversation === null ? null : flow.widget(flow.conversation.widgetId),
  );
  const diffMode = $derived(
    diffLayout === "unified" ? DiffModeEnum.Unified : DiffModeEnum.SplitGitHub,
  );

  interface FlowDiffSource {
    data: {
      oldFile: { fileName: string };
      newFile: { fileName: string };
      hunks: string[];
    };
    /** The first hunk's header, which the renderer does not draw on its own. */
    firstHunk: string | null;
  }

  // One parsed diff source per snapshot file object. A frame that rewrites the
  // file hands over a new object, so a cached instance never shows stale hunks.
  const diffSource = new WeakMap<FlowFile, FlowDiffSource>();

  function diffSourceFor(file: FlowFile): FlowDiffSource {
    let source = diffSource.get(file);
    if (source === undefined) {
      source = {
        data: {
          oldFile: { fileName: file.path },
          newFile: { fileName: file.path },
          hunks: [file.diff],
        },
        firstHunk: file.diff.split("\n").find((line) => line.startsWith("@@")) ?? null,
      };
      diffSource.set(file, source);
    }
    return source;
  }

  function openWidget(entry: FlowWidget): void {
    openTab({ id: `widget:${entry.id}`, kind: "widget", resourceId: entry.id, title: entry.concept });
  }

  function openFile(file: FlowFile): void {
    openTab({
      id: `file:${file.path}`,
      kind: "file",
      resourceId: file.path,
      title: "File diff",
    });
  }

  function openCheckpoint(entry: FlowCheckpoint): void {
    openTab({
      id: `checkpoint:${entry.id}`,
      kind: "checkpoint",
      resourceId: entry.id,
      title: entry.summary,
    });
  }

  const conversationSendPending = createCommandBusy({
    label: "Send",
    evidence: () => flow.conversation?.messages.length,
    refusal: () => connection.refusalRevision("sendFlowConversation"),
  });

  // The render only reads the latch; the answering frame settles it here.
  $effect(() => {
    conversationSendPending.settle();
  });
</script>

{#snippet diffStack(files: FlowFile[])}
  <div class="flow-diff" data-testid="flow-diff" data-layout={diffLayout}>
    {#each files as file (file.path)}
      <div class="flow-diff-file" data-testid="flow-diff-file" data-path={file.path}>
        <div class="flow-diff-file__header" data-testid="flow-diff-header">
          <code class="flow-diff-file__path">{file.path}</code>
          <span class="badge" data-tone={file.status === "deleted" ? "error" : "accent"}>
            {file.status}
          </span>
          <span class="mono muted">+{file.insertions}/-{file.deletions}</span>
          {#if !file.omitted}
            <Button
              variant="outline"
              size="sm"
              class="flow-diff-file__layout"
              label={diffLayout === "unified" ? "Side by side" : "Unified"}
              aria-pressed={diffLayout === "split"}
              data-testid="flow-diff-layout"
              onclick={() => (diffLayout = diffLayout === "unified" ? "split" : "unified")}
            >
              {diffLayout === "unified" ? "Side by side" : "Unified"}
            </Button>
          {/if}
        </div>
        {#if file.omitted}
          <p class="muted flow-diff-file__omitted" data-testid="flow-diff-omitted">
            {file.omitted === "large"
              ? "Content omitted: the file is larger than the review limit."
              : file.omitted === "binary"
                ? "Content omitted: the file is binary."
                : "Content omitted: the link target could not be read."}
          </p>
        {:else}
          {@const source = diffSourceFor(file)}
          {#if source.firstHunk !== null}
            <div class="flow-diff-hunk" data-testid="flow-diff-hunk">{source.firstHunk}</div>
          {/if}
          <DiffView
            data={source.data}
            diffViewMode={diffMode}
            diffViewTheme={layout.theme}
            diffViewHighlight
            diffViewWrap={false}
            diffViewFontSize={12}
          />
        {/if}
      </div>
    {:else}
      <p class="empty">No diff is available for this selection.</p>
    {/each}
  </div>
{/snippet}

{#snippet widgetDetail(entry: FlowWidget)}
  <section
    class="panel"
    data-testid="flow-widget-detail"
    data-widget-id={entry.id}
    data-category={entry.category}
  >
    <div class="panel__header">
      <h2 class="panel__title">{entry.concept}</h2>
      <div class="row-sm">
        <span class="badge" data-tone="accent">{entry.category}</span>
        <Button
          variant="outline"
          data-command={`tab.close.flow.${tab?.id ?? ""}`}
          data-testid="close-flow-widget-detail"
          onclick={() => {
            if (tab !== null) closeTab(tab);
          }}
        >
          Close
        </Button>
      </div>
    </div>
    <div class="panel__body stack-sm">
      <p style="margin: 0;">{entry.summary}</p>
      <p class="muted" style="margin: 0;">{entry.rationale}</p>
      <div>
        <div class="field__label">Files</div>
        <ul class="history-list">
          {#each flow.detailFiles(entry) as file (file.path)}
            <li>
              <Button
                bare
                type="button"
                class="sidebar-item"
                data-testid="flow-widget-file"
                data-command={`flow.file.open.${file.path}`}
                onclick={() => openFile(file)}
              >
                <code class="sidebar-item__label">{file.path}</code>
                <span class="badge" data-tone={file.status === "deleted" ? "error" : "accent"}>
                  {file.status}
                </span>
                <span class="mono muted">+{file.insertions}/-{file.deletions}</span>
              </Button>
            </li>
          {/each}
        </ul>
      </div>
      <div class="row-sm">
        <CommandButton
          variant="secondary"
          label={entry.accepted ? "Unaccept change" : "Accept change"}
          busyLabel={entry.accepted ? "Unaccepting…" : "Accepting…"}
          evidence={() => flow.widget(entry.id)?.accepted}
          command={() => flow.toggleWidget(entry)}
          data-command={`flow.widget.accept.${entry.id}`}
          data-testid="flow-widget-accept"
        >
          {entry.accepted ? "Unaccept change" : "Accept change"}
        </CommandButton>
        <CommandButton
          variant="secondary"
          label="Discuss"
          evidence={() => flow.conversation}
          command={() => flow.discuss(entry)}
          data-command={`flow.widget.discuss.${entry.id}`}
          data-testid="flow-widget-discuss"
        >
          Discuss
        </CommandButton>
        <Button
          variant="outline"
          data-command={`flow.widget.refuse.${entry.id}`}
          data-testid="flow-widget-refuse"
          onclick={() => flow.startRefuse(entry)}
        >
          Refuse
        </Button>
      </div>
      {#if flow.refusingId === entry.id}
        <div class="flow-refuse" data-testid="flow-refuse" style="margin-top: 6px;">
          <textarea
            class="textarea"
            data-testid="refuse-widget-reason"
            placeholder="Optional reason"
            aria-label="Reason for refusing this change"
            bind:value={flow.refuseReason}
          ></textarea>
          <div class="row-sm" style="justify-content: flex-end; margin-top: 4px;">
            <CommandButton
              variant="destructive"
              label="Confirm refuse"
              evidence={() => flow.widgets}
              command={() => flow.confirmRefuse(entry)}
              data-command={`flow.widget.refuse.confirm.${entry.id}`}
              data-testid="confirm-refuse-widget"
            >
              Confirm refuse
            </CommandButton>
            <Button
              variant="outline"
              data-command={`flow.widget.refuse.cancel.${entry.id}`}
              data-testid="cancel-refuse-widget"
              onclick={() => flow.cancelRefuse()}
            >
              Cancel
            </Button>
          </div>
        </div>
      {/if}
    </div>
  </section>
{/snippet}

<div class="flow-mode mode-body" data-testid="flow-view" data-status={flow.status}>
  {#if tab?.kind === "conversation" && flow.conversation !== null}
    <AgentActivityBar
      identity={`${layout.mode}:${tab.id}`}
      label="Widget conversation"
      status="idle"
      activity={flow.conversation.activity}
      waiting={flow.conversation.question !== null}
    />
  {/if}
  {#if flow.errorMessage !== null}
    <p class="message" data-testid="flow-error" data-severity="error" role="alert">
      {flow.errorMessage}
    </p>
  {/if}
  {#if flow.noticeMessage !== null || flow.notice !== null}
    <p class="message" data-testid="flow-notice" data-severity="notice" role="status">
      {flow.noticeMessage ?? flow.notice}
    </p>
  {/if}

  {#if tab === null}
    <p class="empty">No tab is open. Choose a surface from the sidebar.</p>
  {:else if tab.kind === "implementation"}
    <FlowImplementation {openWidget} {openFile} {openCheckpoint} />
  {:else if tab.kind === "flow-goal"}
    <FlowGoal />
  {:else if tab.kind === "history"}
    <div class="scroll-column">
      <section class="panel" data-testid="flow-history">
        <div class="panel__header"><h2 class="panel__title">Past Flow sessions</h2></div>
        <div class="panel__body panel__body--flush">
          {#each flow.history as entry (entry.sessionId)}
            <div class="history-entry" data-testid="flow-history-entry">
              <code>{entry.sessionId}</code>
              <span>{entry.goal}</span>
              {#if entry.pr !== null && isHttpUrl(entry.pr.url)}
                <a href={entry.pr.url} target="_blank" rel="noopener noreferrer">
                  PR #{entry.pr.number}
                </a>
              {:else}
                <span class="muted">no PR</span>
              {/if}
            </div>
          {:else}
            <p class="empty">No past Flow sessions.</p>
          {/each}
        </div>
      </section>
    </div>
  {:else if tab.kind === "widget"}
    {#if activeWidget === null}
      <p class="empty">This change widget is no longer current.</p>
    {:else}
      {@const detailFiles = flow.detailFiles(activeWidget)}
      <DetailSplit id="flow-widget" label="Widget diff">
        {#snippet main()}
          {@render widgetDetail(activeWidget)}
        {/snippet}
        {#snippet detail()}
          <section class="panel" style="height: 100%;">
            <div class="panel__header">
              <h2 class="panel__title">Diff</h2>
              <Button
                variant="outline"
                data-command={`tab.close.flow.${tab.id}`}
                data-testid="close-flow-diff"
                onclick={() => closeTab(tab)}
              >
                Close diff
              </Button>
            </div>
            <div class="panel__body panel__body--flush">
              {@render diffStack(detailFiles)}
            </div>
          </section>
        {/snippet}
      </DetailSplit>
    {/if}
  {:else if tab.kind === "file"}
    {#if focusedFile === null}
      <p class="empty">This file is no longer part of the change.</p>
    {:else}
      <section class="panel" style="height: 100%;" data-testid="flow-file-diff">
        <div class="panel__header">
          <h2 class="panel__title">File diff</h2>
          <Button
            variant="outline"
            data-command={`tab.close.flow.${tab.id}`}
            data-testid="close-flow-diff"
            onclick={() => closeTab(tab)}
          >
            Close diff
          </Button>
        </div>
        <div class="panel__body panel__body--flush">
          {@render diffStack([focusedFile])}
        </div>
      </section>
    {/if}
  {:else if tab.kind === "checkpoint"}
    {#if checkpoint === null}
      <p class="empty">This checkpoint is no longer listed.</p>
    {:else}
      <div class="scroll-column">
        <section class="panel" data-testid="flow-checkpoints">
          <div class="panel__header">
            <h2 class="panel__title">Checkpoint</h2>
            <span class="badge" data-tone={verificationTone(checkpoint.verification)}>
              {checkpoint.verification}
            </span>
          </div>
          <div class="panel__body" data-testid="flow-checkpoint">
            <dl class="kv-grid">
              <dt>Summary</dt><dd>{checkpoint.summary}</dd>
              <dt>Time</dt><dd class="mono">{checkpoint.timestamp}</dd>
              <dt>Files</dt><dd>{checkpoint.files}</dd>
              <dt>Commit</dt><dd><code>{checkpoint.commit}</code></dd>
              <dt>Verification</dt><dd>{checkpoint.verification}</dd>
            </dl>
          </div>
        </section>
      </div>
    {/if}
  {:else if tab.kind === "conversation"}
    {#if flow.conversation === null}
      <p class="empty">No widget conversation is open.</p>
    {:else}
      {@const convo = flow.conversation}
      <DetailSplit id="flow-conversation" label="Conversation diff">
        {#snippet main()}
          <section class="panel" data-testid="flow-conversation" style="height: 100%;">
            <div class="panel__header">
              <h2 class="panel__title">Widget conversation</h2>
              <div class="row-sm">
                <span class="muted" data-testid="flow-conversation-widget">
                  Widget <code>{convo.widgetId}</code>
                </span>
                <CommandButton
                  variant="outline"
                  label="Close"
                  evidence={() => flow.conversation}
                  command={() => flow.closeConversation()}
                  data-command="flow.conversation.close"
                  data-testid="close-flow-conversation"
                >
                  Close
                </CommandButton>
              </div>
            </div>
            <div class="panel__body stack-sm">
              {#if flow.conversationStale}
                <p class="message" data-severity="warning" data-testid="flow-conversation-stale">
                  This change is no longer current. The conversation is read-only, but the
                  conclusion can still be sent.
                </p>
              {/if}
              <div class="stack-xs" data-testid="flow-conversation-messages">
                {#each convo.messages as entry, index (index)}
                  <div class="message" data-role={entry.role}>
                    <div class="notification__meta">{entry.role}</div>
                    <p style="margin: 0;">{entry.text}</p>
                  </div>
                {:else}
                  <p class="empty">No messages yet.</p>
                {/each}
              </div>
              {#if convo.question !== null}
                <FlowQuestion
                  pending={convo.question}
                  target="conversation"
                  testid="flow-conversation-question"
                />
              {/if}
              <form
                class="answer-form"
                onsubmit={(event) => {
                  event.preventDefault();
                  conversationSendPending.start();
                  if (!flow.sendConversation()) conversationSendPending.refuse();
                }}
              >
                <input
                  class="textarea"
                  style="min-height: 28px; padding: 4px 6px;"
                  type="text"
                  bind:value={flow.conversationDraft}
                  placeholder="Message the conversation"
                  aria-label="Conversation message"
                  data-testid="flow-conversation-input"
                />
                <Button
                  variant="default"
                  type="submit"
                  label="Send"
                  busy={conversationSendPending.busy}
                  data-command="flow.conversation.send"
                  data-testid="send-flow-conversation"
                  disabled={flow.conversationDraft.trim().length === 0}
                >
                  Send
                </Button>
              </form>
              {#if conversationSendPending.notice !== null}
                <CommandNotice
                  text={conversationSendPending.notice}
                  ondismiss={() => conversationSendPending.dismiss()}
                />
              {/if}
              <div class="field">
                <label class="field__label" for="flow-conclusion">Conclusion</label>
                <textarea
                  id="flow-conclusion"
                  class="textarea"
                  data-testid="flow-conclusion"
                  bind:value={flow.conclusionDraft}
                ></textarea>
              </div>
              <div class="row-sm" style="justify-content: flex-end;">
                <CommandButton
                  variant="secondary"
                  label="Send conclusion to implementation"
                  evidence={() => flow.decisions}
                  refusal={() => connection.refusalRevision("sendFlowConclusion")}
                  command={() => flow.sendConclusion()}
                  data-command="flow.conclusion.send"
                  data-testid="send-flow-conclusion"
                  disabled={flow.conclusionDraft.trim().length === 0}
                >
                  Send conclusion to implementation
                </CommandButton>
              </div>
            </div>
          </section>
        {/snippet}
        {#snippet detail()}
          <section class="panel" style="height: 100%;">
            <div class="panel__header"><h2 class="panel__title">Widget diff</h2></div>
            {#if conversationWidget === null}
              <p class="empty">The widget is no longer current.</p>
            {:else}
              {@render diffStack(flow.detailFiles(conversationWidget))}
            {/if}
          </section>
        {/snippet}
      </DetailSplit>
    {/if}
  {/if}
</div>
