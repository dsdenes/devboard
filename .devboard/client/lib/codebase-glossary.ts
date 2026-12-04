/**
 * The glossary browser's filter and significance policy.
 *
 * Search matching, the significance floor, and the usage and score lookups
 * belong to the glossary browser alone. Keeping them apart from the Codebase
 * sheet's leaf renderers means a change to glossary search or scoring and a
 * change to the crawler's `Leaf` shape touch different modules.
 */

import { humanize, labelText, labelTexts } from "./codebase-format";
import type {
  Concept,
  ConceptSignificance,
  ConceptUsage,
  Glossary,
  GlossarySignificance,
  GlossaryUsage,
} from "./types";

/** Usage for one concept; zeroes when the server has not measured it. */
export function conceptUsage(
  usage: GlossaryUsage | undefined,
  context: string,
  id: string,
): ConceptUsage {
  return usage?.[context]?.[id] ?? { count: 0, files: 0, examples: [] };
}

/** The score at or above which the page calls a concept significant. */
export const SIGNIFICANCE_FLOOR = 50;

/** The crawl's judgment for one concept, or undefined when it is unscored. */
export function conceptSignificance(
  significance: GlossarySignificance | undefined,
  context: string,
  id: string,
): ConceptSignificance | undefined {
  return significance?.[context]?.[id];
}

/** True when at least one listed concept carries a crawl-authored score. */
export function glossaryHasSignificance(
  glossaries: Glossary[],
  significance: GlossarySignificance | undefined,
): boolean {
  return glossaries.some((context) =>
    (Array.isArray(context.concepts) ? context.concepts : []).some(
      (concept) =>
        concept.status !== "invalidated" &&
        conceptSignificance(significance, context.boundedContext, concept.id) !== undefined,
    ),
  );
}

export interface GlossaryFilter {
  search: string;
  /** Hide a scored concept below the floor; ignored while nothing is scored. */
  significantOnly: boolean;
  floor: number;
  significance?: GlossarySignificance;
}

function matchesSearch(concept: Concept, needle: string): boolean {
  if (needle.length === 0) return true;
  const haystack = [
    concept.id,
    labelText(concept.prefLabels),
    ...labelTexts(concept.altLabels),
    ...labelTexts(concept.definitions),
  ]
    .join(" ")
    .toLowerCase();
  return haystack.includes(needle);
}

/**
 * Terms matching the search and the significance floor, ordered by the crawl's
 * score with unscored terms last. Usage never decides inclusion or order.
 */
export function filterContexts(glossaries: Glossary[], filter: GlossaryFilter): Glossary[] {
  const needle = filter.search.trim().toLowerCase();
  const floorActive =
    filter.significantOnly && glossaryHasSignificance(glossaries, filter.significance);
  return glossaries
    .map((context) => ({
      ...context,
      concepts: (Array.isArray(context.concepts) ? context.concepts : [])
        .filter((concept) => concept.status !== "invalidated")
        .filter((concept) => matchesSearch(concept, needle))
        .filter((concept) => {
          if (!floorActive) return true;
          const entry = conceptSignificance(filter.significance, context.boundedContext, concept.id);
          return entry === undefined || entry.score >= filter.floor;
        })
        .sort((left, right) => {
          const leftScore = conceptSignificance(
            filter.significance,
            context.boundedContext,
            left.id,
          )?.score;
          const rightScore = conceptSignificance(
            filter.significance,
            context.boundedContext,
            right.id,
          )?.score;
          if (leftScore !== rightScore) {
            if (leftScore === undefined) return 1;
            if (rightScore === undefined) return -1;
            return rightScore - leftScore;
          }
          return conceptTitle(left).localeCompare(conceptTitle(right));
        }),
    }))
    .filter((context) => context.concepts.length > 0);
}

export function conceptTitle(concept: Concept): string {
  return labelText(concept.prefLabels) || concept.id;
}

/** A bounded context's display name; never its raw identifier when a title exists. */
export function contextTitle(glossary: Glossary): string {
  return labelText(glossary.titles) || humanize(glossary.boundedContext);
}
