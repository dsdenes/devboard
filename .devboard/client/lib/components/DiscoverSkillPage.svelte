<script lang="ts">
  import { TABS } from "../discover-format";
  import { discover } from "../discover.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    /** The skill page's resource id, or null when no skill page is open. */
    skill: string | null;
  }

  let { skill }: Props = $props();

  const skillText = $derived(skill === null ? "" : discover.skillText(skill));
  const skillTab = $derived(
    skill === null ? null : (TABS.find((entry) => entry.skill === skill) ?? null),
  );
  const skillState = $derived(skill === null ? "pending" : discover.skillState(skill));
  const skillStateTone = $derived(
    skillState === "generated"
      ? "success"
      : skillState === "edited"
        ? "warning"
        : skillState === "missing"
          ? "error"
          : "muted",
  );
  const skillStateLabel = $derived(
    skillState === "missing"
      ? "Live file missing"
      : skillState === "pending"
        ? "Not generated yet"
        : skillState,
  );
</script>

{#if skill === null || skillTab === null}
  <p class="empty">No skill selected.</p>
{:else}
  <div
    class="discover-skill-page"
    data-testid="discover-panel"
    data-tab={skillTab.id}
    aria-label={skillTab.label}
  >
    <PageHeader flat titleWrap title={skillTab.label} testid="discover-skill-header" />

    <div class="discover-skill" data-testid="discover-skill" data-name={skill}>
      <div class="panel discover-skill__panel">
        <div class="panel__header discover-skill__header">
          <div class="discover-skill__identity">
            <h2
              class="panel__title mono discover-skill__title"
              title={`${skill}/SKILL.md`}
            >
              <span class="code-chip discover-skill__path">
                <span class="discover-skill__name">{skill}</span><span
                  class="discover-skill__file">/SKILL.md</span
                >
              </span>
            </h2>
          </div>
          <span
            class="discover-skill__state"
            data-testid="discover-skill-state"
            data-state={skillState}
            data-tone={skillStateTone}
          >
            <span class="discover-skill__state-dot" aria-hidden="true"></span>
            <span class="discover-skill__state-word">{skillStateLabel}</span>
          </span>
        </div>
        <div class="grow discover-skill__body">
          {#if skillState === "pending"}
            <p class="empty discover-skill__pending" data-testid="discover-skill-pending">
              No Discover agent has generated this file yet. Start the agent above to create it.
            </p>
          {:else}
            <pre class="discover-skill__text mono" data-testid="discover-skill-text" aria-label={`${skill} skill text`}>{skillText}</pre>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
