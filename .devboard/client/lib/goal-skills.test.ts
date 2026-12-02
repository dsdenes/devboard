import { expect, test } from "bun:test";
import { connection } from "./connection.svelte";
import { GoalSkillsStore, type GoalSkillsSession } from "./goal-skills.svelte";

function store(overrides: Partial<GoalSkillsSession> = {}): GoalSkillsStore {
  return new GoalSkillsStore({
    controlsDisabled: () => false,
    goalReady: () => true,
    resetting: () => false,
    ...overrides,
  });
}

/** One installed prepare row, and a Discover row whose file is absent. */
const INSTALLED = {
  name: "fixture-conventions",
  description: "Fixture.",
  family: "prepare" as const,
  state: "generated" as const,
};
const PLACEHOLDER = {
  name: "discover-glossary",
  description: "",
  family: "discover" as const,
  state: "missing" as const,
  content: "",
};
const CONTRADICTION = {
  skills: ["alpha", "beta"] as [string, string],
  directives: ["use tabs", "use spaces"] as [string, string],
};

test("a skillsState frame fills the rows and contradictions the Skills tab renders", () => {
  const skills = store();
  expect(
    skills.handleFrame({
      type: "skillsState",
      skills: [INSTALLED, PLACEHOLDER],
      contradictions: [CONTRADICTION],
    }),
  ).toBe("state");

  expect(skills.skills).toEqual([INSTALLED, PLACEHOLDER]);
  expect(skills.contradictions).toEqual([CONTRADICTION]);
  expect(skills.preparedSkills).toEqual([INSTALLED]);
  expect(skills.skillsPrepared).toBe(true);
});

test("a preparation keeps its rows until the stop reports the rewritten set", () => {
  const skills = store();
  skills.handleFrame({ type: "skillsState", skills: [INSTALLED], contradictions: [CONTRADICTION] });

  expect(skills.handleFrame({ type: "skillsPreparationStarted" })).toBe("started");
  expect(skills.skillsPrepActive).toBe(true);
  skills.handleFrame({ type: "skillsState", skills: [], contradictions: [] });
  expect(skills.skills).toEqual([INSTALLED]);

  expect(
    skills.handleFrame({
      type: "skillsPreparationStopped",
      completed: true,
      skills: [PLACEHOLDER],
      contradictions: [],
    }),
  ).toBe("stopped");
  expect(skills.skillsPrepActive).toBe(false);
  expect(skills.skills).toEqual([PLACEHOLDER]);
  expect(skills.contradictions).toEqual([]);
});

test("the goal session gates preparation and deletion", () => {
  const previous = connection.state;
  connection.state = "open";
  try {
    expect(store({ goalReady: () => false }).prepareDisabled).toBe(true);
    expect(store({ controlsDisabled: () => true }).prepareDisabled).toBe(true);
    expect(store().prepareDisabled).toBe(false);
    expect(store({ controlsDisabled: () => true }).skillDeleteDisabled).toBe(true);
    expect(store({ resetting: () => true }).skillDeleteDisabled).toBe(true);
    expect(store().skillDeleteDisabled).toBe(false);
  } finally {
    connection.state = previous;
  }
});
