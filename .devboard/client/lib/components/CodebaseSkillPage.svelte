<script lang="ts">
  import { TABS } from "../codebase-format";
  import { codebase } from "../codebase.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    /** The skill page's resource id, or null when no skill page is open. */
    skill: string | null;
  }

  let { skill }: Props = $props();

  const skillText = $derived(skill === null ? "" : codebase.skillText(skill));
  const skillTab = $derived(
    skill === null ? null : (TABS.find((entry) => entry.skill === skill) ?? null),
  );
  const skillState = $derived(skill === null ? "pending" : codebase.skillState(skill));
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
    class="codebase-skill-page"
    data-testid="codebase-panel"
    data-tab={skillTab.id}
    aria-label={skillTab.label}
  >
    <PageHeader flat titleWrap title={skillTab.label} testid="codebase-skill-header" />

    <div class="codebase-skill" data-testid="codebase-skill" data-name={skill}>
      <div class="panel codebase-skill__panel">
        <div class="panel__header codebase-skill__header">
          <div class="codebase-skill__identity">
            <h2
              class="panel__title mono codebase-skill__title"
              title={`${skill}/SKILL.md`}
            >
              <span class="code-chip codebase-skill__path">
                <span class="codebase-skill__name">{skill}</span><span
                  class="codebase-skill__file">/SKILL.md</span
                >
              </span>
            </h2>
          </div>
          <span
            class="codebase-skill__state"
            data-testid="codebase-skill-state"
            data-state={skillState}
            data-tone={skillStateTone}
          >
            <span class="codebase-skill__state-dot" aria-hidden="true"></span>
            <span class="codebase-skill__state-word">{skillStateLabel}</span>
          </span>
        </div>
        <div class="grow codebase-skill__body">
          {#if skillState === "pending"}
            <p class="empty codebase-skill__pending" data-testid="codebase-skill-pending">
              No Codebase agent has generated this file yet. Start the agent above to create it.
            </p>
          {:else}
            <pre class="codebase-skill__text mono" data-testid="codebase-skill-text" aria-label={`${skill} skill text`}>{skillText}</pre>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
