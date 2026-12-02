<script lang="ts">
  import { connection } from "../connection.svelte";
  import { discover } from "../discover.svelte";
  import { createCommandBusy } from "../command-busy.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Input from "./ui/input.svelte";
  import SourceOnlyMarker from "./SourceOnlyMarker.svelte";

  interface Props {
    /**
     * Only the Overview page offers the manual target: its scope list, its URL
     * field, and Save URL. Every other Discover page reads the active scope and
     * nothing more.
     */
    editable?: boolean;
  }

  let { editable = true }: Props = $props();

  /** The saved-target form's in-flight state; the clone or a refusal answers it. */
  const savePending = createCommandBusy({
    label: "Save URL",
    evidence: () => discover.cloning,
    refusal: () => discover.errorRevision,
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
    discover.remoteTarget !== null
      ? discover.remoteTarget.url
      : (discover.repository ??
          (baseName(connection.projectPath.trim()) || "served checkout")),
  );

  /** The served checkout's own project, named even while a saved target is active. */
  const servedProject = $derived(
    discover.remoteTarget === null
      ? (discover.repository ?? baseName(connection.projectPath.trim()) ?? "served checkout")
      : baseName(connection.projectPath.trim()) || "served checkout",
  );

  /** The active saved target's URL, or null while the served checkout is the scope. */
  const activeUrl = $derived(discover.remoteTarget?.url ?? null);

  /**
   * One selectable row per scope: the served checkout first, then every saved
   * target. A remote target missing from the replay still gets the served row,
   * so the checkout this dashboard serves stays reachable.
   */
  const choosing = $derived(
    editable &&
      discover.remoteAvailable &&
      (discover.retained.length > 0 || discover.remoteTarget !== null),
  );

  /**
   * True while the chooser states the scope itself: the served row is always
   * present, and an active saved target has its own accent row. Only an active
   * target missing from the replay falls back to the line above the list, so
   * the panel never states one scope twice.
   */
  const rowStatesScope = $derived(
    choosing &&
      (activeUrl === null || discover.retained.some((project) => project.url === activeUrl)),
  );
</script>

<section
  class="panel discover-scope"
  data-testid="discover-scope"
  aria-label="Discover scope"
>
  <div class="panel__header">
    <h2 class="panel__title">Discover scope</h2>
    {#if discover.remoteAvailable}
      <SourceOnlyMarker />
    {/if}
  </div>
  <div class="panel__body stack-sm">
    {#if !rowStatesScope}
      <p class="discover-scope__name" title={scopeName} data-testid="discover-scope-name">
        {scopeName}
      </p>
    {/if}
    {#if discover.cloning !== null}
      <p class="discover-remote__cloning" data-testid="discover-remote-cloning">
        Cloning <code class="code-chip">{discover.cloning.url}</code>…
      </p>
    {/if}
    {#if choosing}
      <ul class="discover-remote__list" aria-label="Scope choices">
        <li class="discover-remote__item" data-active={activeUrl === null ? "true" : undefined}>
          <Button
            bare
            class="discover-remote__choose"
            data-testid="discover-remote-clear"
            aria-current={activeUrl === null ? "true" : undefined}
            aria-label={`Use the served checkout ${servedProject}`}
            disabled={discover.remoteChangeDisabled}
            title={discover.remoteChangeTitle}
            onclick={() => {
              if (activeUrl === null) return;
              discover.clearRemote();
            }}
          >
            <span class="discover-remote__kind">Served checkout</span>
            <span class="discover-remote__url" title={servedProject}>{servedProject}</span>
          </Button>
          {#if activeUrl === null}
            <span class="badge" data-tone="accent">Active</span>
          {/if}
        </li>
        {#each discover.retained as project (project.url)}
          <li
            class="discover-remote__item"
            data-active={project.url === activeUrl ? "true" : undefined}
          >
            <Button
              bare
              class="discover-remote__choose"
              data-testid="discover-remote-switch"
              data-url={project.url}
              aria-current={project.url === activeUrl ? "true" : undefined}
              aria-label={`Switch to ${project.url}`}
              disabled={discover.remoteChangeDisabled}
              title={discover.remoteChangeTitle}
              onclick={() => discover.switchRemote(project.url)}
            >
              <span class="discover-remote__url" title={project.url}>{project.url}</span>
            </Button>
            {#if project.url === activeUrl}
              <span class="badge" data-tone="accent">Active</span>
            {/if}
            <CommandButton
              variant="ghost"
              size="sm"
              class="discover-remote__remove"
              label="Remove"
              evidence={() => discover.retained}
              command={() => discover.removeRemote(project.url)}
              data-testid="discover-remote-remove"
              data-url={project.url}
              disabled={discover.remoteChangeDisabled}
              title={discover.remoteChangeTitle}
            >
              Remove
            </CommandButton>
          </li>
        {/each}
      </ul>
    {/if}
    {#if editable && discover.remoteAvailable}
      <form
        class="discover-remote__form"
        onsubmit={(event) => {
          event.preventDefault();
          // The baseline is captured before dispatch so an immediate answer
          // is never missed; a refused dispatch releases the latch at once.
          savePending.start();
          if (discover.saveRemote() === false) savePending.refuse();
        }}
      >
        <label class="discover-remote__label" for="discover-remote-url">
          GitHub repository URL
        </label>
        <div class="discover-remote__form-row">
          <Input
            id="discover-remote-url"
            type="url"
            placeholder="https://github.com/owner/repo"
            autocomplete="off"
            spellcheck="false"
            value={discover.remoteUrl}
            oninput={(event) => (discover.remoteUrl = event.currentTarget.value)}
            data-testid="discover-remote-url"
          />
          <Button
            variant="outline"
            type="submit"
            label="Save URL"
            busy={savePending.busy}
            data-testid="discover-remote-start"
            disabled={discover.remoteStartDisabled}
            title={discover.remoteStartTitle}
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
