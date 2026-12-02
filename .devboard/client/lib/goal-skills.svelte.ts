import { connection } from "./connection.svelte";
import type { SkillContradiction, SkillSummary } from "./types";

type Message = Record<string, unknown>;

/**
 * What one frame did to the installed-skill state. A preparation start and a
 * stop also begin and end the operation's question and activity, which the goal
 * session owns because it renders every operation in one activity panel.
 */
export type SkillsFrameEffect = "state" | "started" | "stopped" | null;

/**
 * The goal-session flags the skills store gates on. Injection keeps the
 * installed-skill subsystem independent of the ADR register, the run, and the
 * reset that the goal session owns.
 */
export interface GoalSkillsSession {
  controlsDisabled(): boolean;
  goalReady(): boolean;
  resetting(): boolean;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isSkill(value: unknown): value is SkillSummary {
  return (
    isObject(value) &&
    typeof value.name === "string" &&
    typeof value.description === "string" &&
    (value.family === undefined || value.family === "prepare" || value.family === "discover") &&
    (value.state === undefined ||
      value.state === "generated" ||
      value.state === "edited" ||
      value.state === "missing") &&
    (value.content === undefined || typeof value.content === "string")
  );
}

function isContradiction(value: unknown): value is SkillContradiction {
  return (
    isObject(value) &&
    Array.isArray(value.skills) &&
    value.skills.length === 2 &&
    value.skills.every((name) => typeof name === "string") &&
    Array.isArray(value.directives) &&
    value.directives.length === 2 &&
    value.directives.every((directive) => typeof directive === "string")
  );
}

/**
 * The prepare-family installed skills: the rows the Goal Skills tab renders,
 * their contradictions, and the preparation operation that writes them. The
 * goal session forwards its three skill frames here; the frame effect tells it
 * how to update the activity panel and question it shares with every run.
 */
export class GoalSkillsStore {
  skills = $state<SkillSummary[]>([]);
  contradictions = $state<SkillContradiction[]>([]);
  skillsPrepActive = $state(false);

  constructor(private readonly session: GoalSkillsSession) {}

  /**
   * The rows whose `SKILL.md` is installed. A Discover row the manifest names
   * while its file is absent carries `state: "missing"` and empty content, so
   * it is a placeholder; it stays listed but never counts as prepared. An older
   * server sends neither field for a skill it has on disk.
   */
  get preparedSkills(): SkillSummary[] {
    return this.skills.filter((skill) => skill.state !== "missing");
  }

  get skillsPrepared(): boolean {
    return this.preparedSkills.length > 0;
  }

  get prepareDisabled(): boolean {
    return this.session.controlsDisabled() || !this.session.goalReady();
  }

  get skillDeleteDisabled(): boolean {
    return !connection.open || this.session.controlsDisabled() || this.session.resetting();
  }

  prepare(): void {
    connection.send({ type: "prepareSkills" });
  }

  delete(name: string): void {
    if (this.skillDeleteDisabled) return;
    connection.send({ type: "deleteSkill", name });
  }

  /** Clears the preparation flag before a reconnect's state requests are sent. */
  resetActiveOperations(): void {
    this.skillsPrepActive = false;
  }

  /**
   * Applies one skill frame. A start and a stop clear or drop the goal
   * session's question, so the effect is returned rather than applied here.
   */
  handleFrame(message: Message): SkillsFrameEffect {
    const type = message.type;

    if (type === "skillsState") {
      if (
        !this.skillsPrepActive &&
        Array.isArray(message.skills) &&
        message.skills.every(isSkill) &&
        Array.isArray(message.contradictions) &&
        message.contradictions.every(isContradiction)
      ) {
        this.skills = message.skills;
        this.contradictions = message.contradictions;
      }
      return "state";
    }

    if (type === "skillsPreparationStarted") {
      this.skillsPrepActive = true;
      return "started";
    }

    if (type === "skillsPreparationStopped") {
      this.skillsPrepActive = false;
      if (
        message.completed === true &&
        Array.isArray(message.skills) &&
        message.skills.every(isSkill)
      ) {
        this.skills = message.skills;
        this.contradictions = Array.isArray(message.contradictions)
          ? message.contradictions.filter(isContradiction)
          : [];
      }
      return "stopped";
    }

    return null;
  }
}
