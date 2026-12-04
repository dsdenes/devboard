<script lang="ts">
  import { connection } from "../connection.svelte";
  import { codebase } from "../codebase.svelte";
  import { createCommandBusy } from "../command-busy.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Input from "./ui/input.svelte";
  import SourceOnlyMarker from "./SourceOnlyMarker.svelte";

  interface Props {
    /**
     * Only the Overview page offers the manual target: its scope list, its URL
     * field, and Save URL. Every other Codebase page reads the active scope and
     * nothing more.
     */
    editable?: boolean;
  }

  let { editable = true }: Props = $props();

  /** The saved-target form's in-flight state; the clone or a refusal answers it. */
  const savePending = createCommandBusy({
    label: "Save URL",
    evidence: () => codebase.cloning,
    refusal: () => codebase.errorRevision,
  });

  // The render only reads the latch; the answering frame settles it here.
  $effect(() => {
    savePending.settle();
  });

  function baseName(path: string): string {
    const trimmed = path.replace(/[\\/]+$/, "");
    const name = trimmed.split(/[\\/]/).pop() ?? "";
    return name;
  }

  /**
   * The scope the whole page follows: the active saved target's URL or the
   * served checkout's project. Both are always named, so no page hides which
   * repository a discovery reads.
   */
  const scopeName = $derived(
    codebase.remoteTarget !== null
      ? codebase.remoteTarget.url
      : (codebase.repository ??
          (baseName(connection.projectPath.trim()) || "served checkout")),
  );

  /** The served checkout's own project, named even while a saved target is active. */
  const servedProject = $derived(
    codebase.remoteTarget === null
      ? (codebase.repository ?? baseName(connection.projectPath.trim()) ?? "served checkout")
      : baseName(connection.projectPath.trim()) || "served checkout",
  );

  /** The active saved target's URL, or null while the served checkout is the scope. */
  const activeUrl = $derived(codebase.remoteTarget?.url ?? null);

  /**
   * One selectable row per scope: the served checkout first, then every saved
   * target. A remote target missing from the replay still gets the served row,
   * so the checkout this dashboard serves stays reachable.
   */
  const choosing = $derived(
    editable &&
      codebase.remoteAvailable &&
      (codebase.retained.length > 0 || codebase.remoteTarget !== null),
  );

  /**
   * True while the chooser states the scope itself: the served row is always
   * present, and an active saved target has its own accent row. Only an active
   * target missing from the replay falls back to the line above the list, so
   * the panel never states one scope twice.
   */
  const rowStatesScope = $derived(
    choosing &&
      (activeUrl === null || codebase.retained.some((project) => project.url === activeUrl)),
  );
</script>

<section
  class="panel codebase-scope"
  data-testid="codebase-scope"
  aria-label="Codebase scope"
>
  <div class="panel__header">
    <h2 class="panel__title">Codebase scope</h2>
    {#if codebase.remoteAvailable}
      <SourceOnlyMarker />
    {/if}
  </div>
  <div class="panel__body stack-sm">
    {#if !rowStatesScope}
      <p class="codebase-scope__name" title={scopeName} data-testid="codebase-scope-name">
        {scopeName}
      </p>
    {/if}
    {#if codebase.cloning !== null}
      <p class="codebase-remote__cloning" data-testid="codebase-remote-cloning">
        Cloning <code class="code-chip">{codebase.cloning.url}</code>…
      </p>
    {/if}
    {#if choosing}
      <ul class="codebase-remote__list" aria-label="Scope choices">
        <li class="codebase-remote__item" data-active={activeUrl === null ? "true" : undefined}>
          <Button
            bare
            class="codebase-remote__choose"
            data-testid="codebase-remote-clear"
            aria-current={activeUrl === null ? "true" : undefined}
            aria-label={`Use the served checkout ${servedProject}`}
            disabled={codebase.remoteChangeDisabled}
            title={codebase.remoteChangeTitle}
            onclick={() => {
              if (activeUrl === null) return;
              codebase.clearRemote();
            }}
          >
            <span class="codebase-remote__kind">Served checkout</span>
            <span class="codebase-remote__url" title={servedProject}>{servedProject}</span>
          </Button>
          {#if activeUrl === null}
            <span class="badge" data-tone="accent">Active</span>
          {/if}
        </li>
        {#each codebase.retained as project (project.url)}
          <li
            class="codebase-remote__item"
            data-active={project.url === activeUrl ? "true" : undefined}
          >
            <Button
              bare
              class="codebase-remote__choose"
              data-testid="codebase-remote-switch"
              data-url={project.url}
              aria-current={project.url === activeUrl ? "true" : undefined}
              aria-label={`Switch to ${project.url}`}
              disabled={codebase.remoteChangeDisabled}
              title={codebase.remoteChangeTitle}
              onclick={() => codebase.switchRemote(project.url)}
            >
              <span class="codebase-remote__url" title={project.url}>{project.url}</span>
            </Button>
            {#if project.url === activeUrl}
              <span class="badge" data-tone="accent">Active</span>
            {/if}
            <CommandButton
              variant="ghost"
              size="sm"
              class="codebase-remote__remove"
              label="Remove"
              evidence={() => codebase.retained}
              command={() => codebase.removeRemote(project.url)}
              data-testid="codebase-remote-remove"
              data-url={project.url}
              disabled={codebase.remoteChangeDisabled}
              title={codebase.remoteChangeTitle}
            >
              Remove
            </CommandButton>
          </li>
        {/each}
      </ul>
    {/if}
    {#if editable && codebase.remoteAvailable}
      <form
        class="codebase-remote__form"
        onsubmit={(event) => {
          event.preventDefault();
          // The baseline is captured before dispatch so an immediate answer
          // is never missed; a refused dispatch releases the latch at once.
          savePending.start();
          if (codebase.saveRemote() === false) savePending.refuse();
        }}
      >
        <label class="codebase-remote__label" for="codebase-remote-url">
          GitHub repository URL
        </label>
        <div class="codebase-remote__form-row">
          <Input
            id="codebase-remote-url"
            type="url"
            placeholder="https://github.com/owner/repo"
            autocomplete="off"
            spellcheck="false"
            value={codebase.remoteUrl}
            oninput={(event) => (codebase.remoteUrl = event.currentTarget.value)}
            data-testid="codebase-remote-url"
          />
          <Button
            variant="outline"
            type="submit"
            label="Save URL"
            busy={savePending.busy}
            data-testid="codebase-remote-start"
            disabled={codebase.remoteStartDisabled}
            title={codebase.remoteStartTitle}
          >
            Save URL
          </Button>
        </div>
      </form>
      {#if savePending.notice !== null}
        <CommandNotice text={savePending.notice} ondismiss={() => savePending.dismiss()} />
      {/if}
    {/if}
  </div>
</section>
