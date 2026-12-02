<script lang="ts">
  import type { WorkspaceTab } from "../layout.svelte";
  import DraftsPage from "./DraftsPage.svelte";
  import IssuesAgentFocus from "./IssuesAgentFocus.svelte";
  import IssuesAgentsPage from "./IssuesAgentsPage.svelte";
  import IssuesOverviewPage from "./IssuesOverviewPage.svelte";
  import IssuesQueuePage from "./IssuesQueuePage.svelte";
  import IssuesRunsPage from "./IssuesRunsPage.svelte";

  interface Props {
    tab: WorkspaceTab | null;
    openTab?: (tab: WorkspaceTab) => void;
    closeTab?: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  const page = $derived(
    tab?.kind === "drafts"
      ? "drafts"
      : tab?.kind === "queue"
        ? "queue"
        : tab?.kind === "runs"
          ? "runs"
          : tab?.kind === "agents"
            ? "agents"
            : tab?.kind === "agent"
              ? "agent"
              : "overview",
  );

  function closeFocus(current: WorkspaceTab): void {
    closeTab?.(current);
  }

  function openRuns(): void {
    openTab?.({ id: "runs", kind: "runs", resourceId: "runs", title: "Runs" });
  }

  function openOverview(): void {
    openTab?.({ id: "overview", kind: "overview", resourceId: "overview", title: "Overview" });
  }
</script>

{#if page === "overview"}
  <IssuesOverviewPage />
{:else if page === "agents"}
  <IssuesAgentsPage {openTab} openOverview={openOverview} />
{:else if page === "agent" && tab !== null}
  <IssuesAgentFocus {tab} close={() => closeFocus(tab)} openRuns={openRuns} />
{:else if page === "queue"}
  <IssuesQueuePage />
{:else if page === "drafts"}
  <DraftsPage />
{:else}
  <IssuesRunsPage />
{/if}
