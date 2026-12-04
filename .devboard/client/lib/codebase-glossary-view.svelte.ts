/**
 * The glossary browser's own view state.
 *
 * Search text, the significance floor, and the significant-only toggle are
 * client-only presentation state: no Codebase frame carries them, and only the
 * glossary panel writes them. Keeping them beside the socket mirror instead of
 * inside it means a change to glossary search semantics and a change to the
 * Codebase wire protocol touch different units.
 */

import { filterContexts, SIGNIFICANCE_FLOOR } from "./codebase-glossary";
import type { Glossary, GlossarySignificance } from "./types";

export class GlossaryView {
  search = $state("");
  /** Significance floor a listed term needs to stay listed. */
  threshold = $state(SIGNIFICANCE_FLOOR);
  /** Hide scored terms below the floor; on by default. */
  significantOnly = $state(true);

  /** The mirrored contexts this view's search and floor leave listed. */
  filteredContexts(contexts: Glossary[], significance: GlossarySignificance): Glossary[] {
    return filterContexts(contexts, {
      search: this.search,
      significantOnly: this.significantOnly,
      floor: this.threshold,
      significance,
    });
  }

  setSearch(value: string): void {
    this.search = value;
  }

  setThreshold(value: number): void {
    if (!Number.isFinite(value)) return;
    this.threshold = Math.min(100, Math.max(0, Math.round(value)));
  }

  setSignificantOnly(value: boolean): void {
    this.significantOnly = value;
  }

  /** Restores the default view: no search, the floor, and the filter on. */
  reset(): void {
    this.search = "";
    this.threshold = SIGNIFICANCE_FLOOR;
    this.significantOnly = true;
  }
}

export const glossaryView = new GlossaryView();
