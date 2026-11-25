<script lang="ts">
  import { connection } from "../connection.svelte";
  import { discover } from "../discover.svelte";
  import { createCommandBusy } from "../command-busy.svelte";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import CommandNotice from "./CommandNotice.svelte";
  import Input from "./ui/input.svelte";
  import SourceOnlyBadge from "./SourceOnlyBadge.svelte";

  interface Props {
    /**
     * Only the Overview page offers the manual target: its URL field, Save
     * URL, saved-target selector, saved list, and Clear. Every other Discover
     * page reads the active scope and nothing more.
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

  /** The retained dropdown; a served checkout leaves it with no option chosen. */
  let remoteSelect = $state<HTMLSelectElement | null>(null);
  $effect(() => {
    const select = remoteSelect;
    if (select === null) return;
    const active = discover.remoteTarget?.url ?? "";
    select.selectedIndex = discover.retained.findIndex((project) => project.url === active);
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
          baseName(connection.projectPath.trim()) ??
          "served checkout"),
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
      <SourceOnlyBadge />
    {/if}
    <span
      class="badge"
      data-tone={discover.remoteTarget !== null ? "accent" : "muted"}
      data-testid="discover-scope-kind"
    >
      {discover.remoteTarget !== null ? "Saved target" : "Served checkout"}
    </span>
    {#if editable && discover.retained.length > 0}
      <span class="panel__subtitle">{discover.retained.length} saved</span>
    {/if}
  </div>
  <div class="panel__body stack-sm">
    <p class="discover-scope__name" data-testid="discover-scope-name">{scopeName}</p>
    {#if discover.cloning !== null}
      <p class="discover-remote__cloning" data-testid="discover-remote-cloning">
        Cloning <code class="code-chip">{discover.cloning.url}</code>…
      </p>
    {/if}
    {#if editable && discover.remoteAvailable}
      {#if discover.retained.length > 0}
        <div class="discover-remote__toolbar">
          <label class="discover-remote__label" for="discover-remote-select">Saved target</label>
          <select
            id="discover-remote-select"
            class="discover-remote__select"
            data-testid="discover-remote-select"
            bind:this={remoteSelect}
            disabled={discover.remoteChangeDisabled}
            title={discover.remoteChangeTitle}
            onchange={(event) => discover.switchRemote(event.currentTarget.value)}
          >
            {#each discover.retained as project (project.url)}
              <option value={project.url}>{project.url}</option>
            {/each}
          </select>
        </div>
        <ul class="discover-remote__list" aria-label="Saved targets">
          {#each discover.retained as project (project.url)}
            <li
              class="discover-remote__item"
              class:discover-remote__item--active={project.url === discover.remoteTarget?.url}
            >
              <span class="discover-remote__url" title={project.url}>{project.url}</span>
              {#if project.url === discover.remoteTarget?.url}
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
          Save a GitHub repository as the manual target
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
      {#if discover.remoteTarget !== null}
        <div class="discover-scope__footer">
          <CommandButton
            variant="ghost"
            size="sm"
            label="Clear"
            evidence={() => discover.remoteTarget}
            command={() => discover.clearRemote()}
            data-testid="discover-remote-clear"
            disabled={discover.remoteChangeDisabled}
            title={discover.remoteChangeTitle}
          >
            Clear
          </CommandButton>
        </div>
      {/if}
    {/if}
  </div>
</section>
