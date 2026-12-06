<script lang="ts">
  import { goalSkills } from "../goal.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import { renderSkillDocument } from "../skill-document";
  import Button from "./ui/button.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    tab: WorkspaceTab;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  const skillRecord = $derived(
    goalSkills.skills.find((entry) => entry.name === tab.resourceId) ?? null,
  );
  const skillDocument = $derived(
    skillRecord?.content === undefined ? "" : renderSkillDocument(skillRecord.content),
  );

  function openSkills(): void {
    openTab({ id: "skills", kind: "skills", resourceId: "skills", title: "Skills" });
  }
</script>

{#if skillRecord === null}
  <div class="goal-page">
    <section class="panel">
      <div class="panel__body stack-sm">
        <p class="empty" style="padding: 0;">This skill is no longer prepared.</p>
        <div class="row-sm">
          <Button variant="default" data-command="goal.skills.open" onclick={openSkills}>
            Back to skills
          </Button>
        </div>
      </div>
    </section>
  </div>
{:else}
  <div class="goal-page goal-page--fill">
    <PageHeader eyebrow="Skill" title={skillRecord.name} testid="skill-header">
      {#snippet actions()}
        <Button
          variant="outline"
          data-command="goal.skills.open"
          data-testid="back-to-skills"
          onclick={openSkills}
        >
          Back to skills
        </Button>
        <Button
          variant="outline"
          data-command={`tab.close.goal.${tab.id}`}
          data-testid="close-skill"
          onclick={() => closeTab(tab)}
        >
          Close
        </Button>
      {/snippet}
    </PageHeader>

    <section class="panel goal-skill" data-testid="skill-page">
      <div class="panel__body">
        <div
          class="skill__detail"
          data-testid="skill-content"
          data-name={skillRecord.name}
          role="region"
          aria-label={`${skillRecord.name} content`}
        >
          <p class="skill__path" title={`.omp/skills/${skillRecord.name}/SKILL.md`}>
            .omp/skills/{skillRecord.name}/SKILL.md
          </p>
          {#if skillRecord.content !== undefined && skillRecord.content.length > 0}
            {#if skillDocument.length > 0}
              <div class="skill__document" data-testid="skill-content-text">
                {@html skillDocument}
              </div>
            {:else}
              <p class="empty" style="padding: 0;">
                This skill's file carries only preparation metadata; there are no instructions
                to read.
              </p>
            {/if}
          {:else}
            <p class="empty" style="padding: 0;">
              This skill has no file on disk; prepare the skills again to write it.
            </p>
          {/if}
        </div>
      </div>
    </section>
  </div>
{/if}
