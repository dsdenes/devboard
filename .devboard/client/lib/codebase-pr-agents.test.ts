import { describe, expect, test } from "bun:test";
import type { ConnectionStore } from "./connection.svelte";
import { SECTION_TABS, SKILL_TABS, TABS } from "./codebase-format";
import { CodebaseStore } from "./codebase.svelte";
import { DISCOVER_AGENTS } from "../../lib/discover-agents.ts";

const AGENT_IDS = [
  "sheet",
  "discover-testing-strategy",
  "discover-naming-conventions",
  "discover-coding-conventions",
  "discover-architecture-boundaries",
  "discover-glossary",
  "discover-pr-style",
  "discover-pr-knowledge",
];
const SECTION_IDS = ["overview", "glossary", "pr-style", "pr-comment-knowledge"];
const SKILL_NAMES = [
  "discover-testing-strategy",
  "discover-naming-conventions",
  "discover-coding-conventions",
  "discover-architecture-boundaries",
  "discover-glossary",
  "pr-style-profile",
  "pr-comment-knowledge",
];
const SKILL_TAB_IDS = [...SKILL_NAMES.slice(0, 6), "pr-comment-knowledge-skill"];

function socket(sent: Array<Record<string, unknown>>): ConnectionStore {
  return {
    open: true,
    send: (message: Record<string, unknown>) => {
      sent.push(message);
      return true;
    },
  } as unknown as ConnectionStore;
}

describe("the Codebase agent surface", () => {
  test("lists exactly the eight agents, four pages, and seven skills", () => {
    expect(DISCOVER_AGENTS.map((agent) => agent.id) as string[]).toEqual(AGENT_IDS);
    expect(SECTION_TABS.map((tab) => tab.id) as string[]).toEqual(SECTION_IDS);
    expect(SKILL_TABS.map((tab) => tab.skill) as string[]).toEqual(SKILL_NAMES);
    expect(SKILL_TABS.map((tab) => tab.id) as string[]).toEqual(SKILL_TAB_IDS);
    expect(TABS.map((tab) => tab.id) as string[]).toEqual([
      ...SECTION_IDS,
      ...SKILL_TAB_IDS,
    ]);
    expect(new Set(TABS.map((tab) => tab.id)).size).toBe(TABS.length);
  });

  test("shows each new agent's label, command, and owned skill", () => {
    expect(DISCOVER_AGENTS.find((agent) => agent.id === "discover-pr-style")).toMatchObject({
      label: "PR Style",
      command: "/discover-pr-style",
      promptFile: "pr-style.md",
      skill: "pr-style-profile",
    });
    expect(DISCOVER_AGENTS.find((agent) => agent.id === "discover-pr-knowledge")).toMatchObject({
      label: "PR Comment Knowledge",
      command: "/discover-pr-knowledge",
      promptFile: "devboard-collect-pr-knowledge.md",
      skill: "pr-comment-knowledge",
    });
  });

  test("keeps no Contribution id, page, card, or skill", () => {
    const ids = [
      ...DISCOVER_AGENTS.map((agent) => agent.id),
      ...TABS.map((tab) => tab.id),
      ...TABS.map((tab) => tab.skill ?? ""),
    ];
    expect(ids.some((id) => id.includes("contribution"))).toBe(false);
    expect(ids).not.toContain("codebase-contribution");
  });
});

describe("the PR Comment Knowledge count control", () => {
  test("defaults to 100 and accepts 0 for all history", () => {
    const codebase = new CodebaseStore(socket([]));
    expect(codebase.prKnowledgeCount).toBe("100");
    expect(codebase.prKnowledgeCountValue).toBe(100);
    codebase.setPrKnowledgeCount("0");
    expect(codebase.prKnowledgeCountError).toBeNull();
    expect(codebase.prKnowledgeCountValue).toBe(0);
  });

  test("refuses a blank, negative, or non-integer value with a concrete message", () => {
    const codebase = new CodebaseStore(socket([]));
    for (const value of ["", "   ", "-1", "1.5", "ten"]) {
      codebase.setPrKnowledgeCount(value);
      const error = codebase.prKnowledgeCountError;
      expect(error).not.toBeNull();
      expect(error).toContain("0 for all pull requests");
      expect(codebase.prKnowledgeCountValue).toBeNull();
      expect(codebase.agentStartTitle("discover-pr-knowledge")).toBe(error ?? "");
      expect(codebase.agentStartDisabled("discover-pr-knowledge")).toBe(true);
    }
  });

  test("sends the chosen count with the start and none for another agent", () => {
    const sent: Array<Record<string, unknown>> = [];
    const codebase = new CodebaseStore(socket(sent));
    codebase.setPrKnowledgeCount("3");
    expect(codebase.startAgent("discover-pr-knowledge")).toBe(true);
    codebase.setPrKnowledgeCount("0");
    expect(codebase.startAgent("discover-pr-knowledge")).toBe(true);
    expect(codebase.startAgent("discover-pr-style")).toBe(true);
    expect(sent).toEqual([
      { type: "codebaseAgent", agent: "discover-pr-knowledge", count: 3 },
      { type: "codebaseAgent", agent: "discover-pr-knowledge", count: 0 },
      { type: "codebaseAgent", agent: "discover-pr-style" },
    ]);
  });

  test("sends nothing while the typed value is refused", () => {
    const sent: Array<Record<string, unknown>> = [];
    const codebase = new CodebaseStore(socket(sent));
    codebase.setPrKnowledgeCount("-2");
    expect(codebase.startAgent("discover-pr-knowledge")).toBe(false);
    expect(sent).toEqual([]);
  });
});
