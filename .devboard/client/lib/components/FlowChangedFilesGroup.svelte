<script lang="ts">
  import Button from "./ui/button.svelte";
  import ChevronsDownUp from "lucide-svelte/icons/chevrons-down-up";
  import ChevronsUpDown from "lucide-svelte/icons/chevrons-up-down";
  import { flow } from "../flow.svelte";
  import { layout } from "../layout.svelte";
  import {
    buildFlowFileTree,
    flowFileStatusLetter,
    type FlowFileTreeFolder,
    type FlowFileTreeLeaf,
  } from "../flow-file-tree";
  import type { FlowFile } from "../types";

  interface Props {
    openFile: (file: FlowFile) => void;
  }

  let { openFile }: Props = $props();

  const GROUP_KEY = "group:files";
  const tree = $derived(buildFlowFileTree(flow.files));
  const expanded = $derived(!layout.flowMenuCollapsed(flow.sessionId, GROUP_KEY));
  const folderKeys = $derived(folderKeysOf(tree));
  const everyFolderExpanded = $derived(
    folderKeys.every((key) => !layout.flowMenuCollapsed(flow.sessionId, key)),
  );

  /** The saved key for every rendered directory, parents before children. */
  function folderKeysOf(folder: FlowFileTreeFolder): string[] {
    const keys: string[] = [];
    for (const child of folder.folders) {
      keys.push(`folder:${child.path}`, ...folderKeysOf(child));
    }
    return keys;
  }

  function toggle(key: string): void {
    layout.toggleFlowMenu(flow.sessionId, key);
  }

  /**
   * Closes every folder while one is open; otherwise opens the group and every
   * folder, so one click on a closed group shows the whole tree.
   */
  function toggleEveryFolder(): void {
    if (everyFolderExpanded) {
      layout.setFlowMenuCollapsed(flow.sessionId, folderKeys, true);
    } else {
      layout.setFlowMenuCollapsed(flow.sessionId, [GROUP_KEY, ...folderKeys], false);
    }
  }

  /** The tree starts inside the group: a directory never sits level with it. */
  function indent(depth: number): string {
    return `padding-left: ${18 + depth * 12}px;`;
  }
</script>

{#snippet fileRow(leaf: FlowFileTreeLeaf, depth: number)}
  <Button
    bare
    class="sidebar-item"
    style={indent(depth)}
    data-testid="flow-file-tree-file"
    data-path={leaf.file.path}
    data-status={leaf.file.status}
    data-command={`flow.file.open.${leaf.file.path}`}
    onclick={() => openFile(leaf.file)}
  >
    <span class="sidebar-item__label">{leaf.name}</span>
    <span class="badge" data-tone={leaf.file.status === "deleted" ? "error" : "accent"}>
      {flowFileStatusLetter(leaf.file.status)}
    </span>
  </Button>
{/snippet}

{#snippet folderNode(folder: FlowFileTreeFolder, depth: number)}
  {@const key = `folder:${folder.path}`}
  {@const open = !layout.flowMenuCollapsed(flow.sessionId, key)}
  <Button
    bare
    class="sidebar-item sidebar-item--folder"
    style={indent(depth)}
    aria-expanded={open}
    data-testid="flow-file-tree-folder"
    data-path={folder.path}
    data-command={`flow.folder.toggle.${folder.path}`}
    onclick={() => toggle(key)}
  >
    <span class="sidebar-item__toggle" aria-hidden="true">{open ? "▾" : "▸"}</span>
    <span class="sidebar-item__label">{folder.name}</span>
  </Button>
  {#if open}
    {#each folder.folders as child (child.path)}
      {@render folderNode(child, depth + 1)}
    {/each}
    {#each folder.files as leaf (leaf.file.path)}
      {@render fileRow(leaf, depth + 1)}
    {/each}
  {/if}
{/snippet}

<div class="sidebar-item sidebar-item--group sidebar-item--row">
  <Button
    bare
    class="sidebar-item__action"
    aria-expanded={expanded}
    data-testid="flow-files-group-header"
    data-command="flow.files.toggle"
    onclick={() => toggle(GROUP_KEY)}
  >
    <span class="sidebar-item__toggle" aria-hidden="true">{expanded ? "▾" : "▸"}</span>
    <span class="sidebar-item__label">Changed files</span>
    <span class="sidebar-item__meta">{flow.files.length}</span>
  </Button>
  {#if folderKeys.length > 0}
    <Button
      bare
      class="sidebar-item__expansion"
      aria-label={everyFolderExpanded ? "Collapse all folders" : "Expand all folders"}
      title={everyFolderExpanded ? "Collapse all folders" : "Expand all folders"}
      data-testid="flow-files-expansion"
      data-command="flow.files.expansion"
      onclick={toggleEveryFolder}
    >
      {#if everyFolderExpanded}
        <ChevronsDownUp size={12} aria-hidden="true" />
      {:else}
        <ChevronsUpDown size={12} aria-hidden="true" />
      {/if}
    </Button>
  {/if}
</div>
{#if expanded}
  <div data-testid="flow-files-tree">
    {#each tree.folders as folder (folder.path)}
      {@render folderNode(folder, 0)}
    {/each}
    {#each tree.files as leaf (leaf.file.path)}
      {@render fileRow(leaf, 0)}
    {/each}
    {#if tree.folders.length === 0 && tree.files.length === 0}
      <p class="sidebar-empty">No changed files.</p>
    {/if}
  </div>
{/if}
