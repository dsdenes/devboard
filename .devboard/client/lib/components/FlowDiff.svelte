<script lang="ts">
  import { DiffView, DiffModeEnum } from "@git-diff-view/svelte";
  import "@git-diff-view/svelte/styles/diff-view.css";
  import { layout } from "../layout.svelte";
  import type { FlowFile } from "../types";
  import Button from "./ui/button.svelte";

  interface Props {
    /** The changed files this surface shows, in path order. */
    files: FlowFile[];
  }

  let { files }: Props = $props();

  /** The diff layout this surface opens in and keeps while it stays mounted. */
  let diffLayout = $state<"unified" | "split">("unified");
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

  function toggleLayout(): void {
    diffLayout = diffLayout === "unified" ? "split" : "unified";
  }
</script>

<div class="flow-diff" data-testid="flow-diff" data-layout={diffLayout}>
  {#if files.length > 1}
    <div class="flow-diff-toolbar">
      <Button
        variant="outline"
        size="sm"
        label={diffLayout === "unified" ? "Side by side" : "Unified"}
        aria-pressed={diffLayout === "split"}
        data-testid="flow-diff-layout"
        onclick={toggleLayout}
      >
        {diffLayout === "unified" ? "Side by side" : "Unified"}
      </Button>
    </div>
  {/if}
  {#each files as file (file.path)}
    <div class="flow-diff-file" data-testid="flow-diff-file" data-path={file.path}>
      <div class="flow-diff-file__header" data-testid="flow-diff-header">
        <code class="flow-diff-file__path">{file.path}</code>
        <span class="badge" data-tone={file.status === "deleted" ? "error" : "accent"}>
          {file.status}
        </span>
        <span class="mono muted">+{file.insertions}/-{file.deletions}</span>
        {#if !file.omitted && files.length === 1}
          <Button
            variant="outline"
            size="sm"
            class="flow-diff-file__layout"
            label={diffLayout === "unified" ? "Side by side" : "Unified"}
            aria-pressed={diffLayout === "split"}
            data-testid="flow-diff-layout"
            onclick={toggleLayout}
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
