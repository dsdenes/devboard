<script lang="ts">
  import { connection } from "../connection.svelte";
  import { goalSkills } from "../goal.svelte";
  import type { WorkspaceTab } from "../layout.svelte";
  import Trash2 from "lucide-svelte/icons/trash-2";
  import type { SkillSummary } from "../types";
  import Button from "./ui/button.svelte";
  import CommandButton from "./CommandButton.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import PageHeader from "./ui/page-header.svelte";

  interface Props {
    tab: WorkspaceTab;
    openTab: (tab: WorkspaceTab) => void;
    closeTab: (tab: WorkspaceTab) => void;
  }

  let { tab, openTab, closeTab }: Props = $props();

  let deleteTarget = $state<string | null>(null);

  function openSkill(entry: SkillSummary): void {
    openTab({ id: `skill:${entry.name}`, kind: "skill", resourceId: entry.name, title: entry.name });
  }
</script>

<div class="goal-page goal-page--fill">
  <PageHeader title="Skills" testid="skills-header">
    {#snippet meta()}
      {#if goalSkills.contradictions.length > 0}
        <span class="badge" data-tone="error">
          {goalSkills.contradictions.length} contradiction{goalSkills.contradictions.length === 1 ? "" : "s"}
        </span>
      {/if}
    {/snippet}
    {#snippet actions()}
      <CommandButton
        variant="secondary"
        label="Prepare skills again"
        evidence={() => goalSkills.skillsPrepActive}
        refusal={() => connection.refusalRevision("prepareSkills")}
        command={() => goalSkills.prepare()}
        data-command="goal.skills.prepare"
        data-testid="prepare-skills-overlay"
        disabled={goalSkills.prepareDisabled}
      >
        Prepare skills again
      </CommandButton>
      <Button
        variant="outline"
        data-command={`tab.close.goal.${tab.id}`}
        data-testid="close-skills"
        onclick={() => closeTab(tab)}
      >
        Close
      </Button>
    {/snippet}
  </PageHeader>

  <section class="panel goal-skills" data-testid="skills-overlay">
    <div class="panel__header">
      <h2 class="panel__title">
        Prepared skills <span class="mono" data-testid="skills-count">{goalSkills.preparedSkills.length}</span>
      </h2>
      <span class="muted">Read by implementing agents</span>
    </div>
    <div class="panel__body stack-sm">
      {#if goalSkills.skills.length === 0}
        <p class="empty" style="padding: 0;">
          No skills prepared yet. Prepare them from the saved goal before starting implementation.
        </p>
      {:else}
        <table class="skill-table" data-testid="skills-table">
          <thead>
            <tr>
              <th scope="col" class="skill-table__name-heading">Skill</th>
              <th scope="col">Description</th>
              <th scope="col" class="skill-table__actions-heading" aria-label="Actions"></th>
            </tr>
          </thead>
          <tbody>
            {#each goalSkills.skills as skill (skill.name)}
              <tr
                class="skill-table__row"
                data-testid="skill"
                data-name={skill.name}
                tabindex="0"
                onclick={(event) => {
                  if ((event.target as HTMLElement).closest("button") !== null) return;
                  openSkill(skill);
                }}
                onkeydown={(event) => {
                  if (event.target !== event.currentTarget) return;
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    openSkill(skill);
                  }
                }}
              >
                <td class="skill-table__name">
                  <span class="mono skill__name">{skill.name}</span>
                </td>
                <td class="skill-table__description">{skill.description}</td>
                <td class="skill-table__actions">
                  {#if (skill.family ?? "prepare") === "prepare"}
                    <Button
                      bare
                      type="button"
                      class="skill__delete"
                      data-command={`goal.skills.delete.${skill.name}`}
                      data-testid="delete-skill"
                      data-name={skill.name}
                      aria-label={`Delete ${skill.name}`}
                      title={`Delete ${skill.name} from .omp/skills/`}
                      disabled={goalSkills.skillDeleteDisabled}
                      onclick={() => (deleteTarget = skill.name)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </Button>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}

      {#if goalSkills.contradictions.length > 0}
        <ul class="history-list goal-contradictions" data-testid="skills-contradictions">
          {#each goalSkills.contradictions as contradiction}
            <li class="message" data-severity="warning">
              <strong>{contradiction.skills[0]}</strong> and
              <strong>{contradiction.skills[1]}</strong> state opposite policies:
              “{contradiction.directives[0]}” vs “{contradiction.directives[1]}”.
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </section>
</div>

<ConfirmDialog
  open={deleteTarget !== null}
  title="Delete skill"
  message={deleteTarget === null
    ? ""
    : `Delete "${deleteTarget}" from .omp/skills/? Implementing agents will no longer read it.`}
  confirmLabel="Delete skill"
  destructive
  testid="delete-skill-confirmation"
  confirmCommand="goal.skills.delete.confirm"
  cancelCommand="goal.skills.delete.cancel"
  evidence={() => goalSkills.skills}
  refusal={() => connection.refusalRevision("deleteSkill")}
  onconfirm={() => {
    if (deleteTarget !== null) goalSkills.delete(deleteTarget);
    deleteTarget = null;
  }}
  oncancel={() => (deleteTarget = null)}
/>
