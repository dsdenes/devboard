/**
 * One OMP slash command as the page renders it: read-only, with the invocation
 * the live session offers and the package's ownership mark.
 */
export interface OmpCommandRow {
  name: string;
  description: string;
  /** The command's own `argument-hint`, verbatim, or empty when it has none. */
  argumentHint: string;
  /** The package ships this command; the row shows `Managed`. */
  managed: boolean;
  /** The name starts with `background-agent-`; the row shows `Background agent`. */
  backgroundAgent: boolean;
  /** The name starts with `discover-`; the row shows `Discover`. */
  discover: boolean;
  /** The name starts with `flow-`; the row shows `Flow`. */
  flow: boolean;
  /** The name starts with `goal-`; the row shows `Goal`. */
  goal: boolean;
}

/**
 * The command rows the server sent, managed rows first and each group by name,
 * so the package's own commands lead the list whatever order the server sends.
 * A malformed row is dropped rather than rendered with a name the filesystem
 * never had.
 */
export function commandRows(value: unknown): OmpCommandRow[] {
  if (!Array.isArray(value)) return [];
  const rows: OmpCommandRow[] = [];
  for (const entry of value) {
    if (typeof entry !== "object" || entry === null) continue;
    const row = entry as Record<string, unknown>;
    if (typeof row.name !== "string" || row.name.length === 0) continue;
    rows.push({
      name: row.name,
      description: typeof row.description === "string" ? row.description : "",
      argumentHint: typeof row.argumentHint === "string" ? row.argumentHint : "",
      managed: row.managed === true,
      backgroundAgent: row.backgroundAgent === true,
      discover: row.discover === true,
      flow: row.flow === true,
      goal: row.goal === true,
    });
  }
  return rows.sort(
    (left, right) =>
      Number(right.managed) - Number(left.managed) || left.name.localeCompare(right.name),
  );
}

/**
 * Holds every command installed under the repository's `.omp/commands` root.
 * The scheduler reads it at the OMP commands page's cadence; the client never
 * carries its own list.
 */
export class OmpCommandsStore {
  commands = $state<OmpCommandRow[]>([]);
  loaded = $state(false);

  handleEvent(message: Record<string, unknown>): void {
    if (message.type !== "ompCommands") return;
    this.commands = commandRows(message.commands);
    this.loaded = true;
  }
}

export const ompCommands = new OmpCommandsStore();
