/** The answers of the triage inbox (D238); `types.ts` holds those of everything else. */

/** One proposal: what `task.triage_list` answers of it. It has no uuid: `task.get` gives that before anything is decided. */
export interface Proposal {
  short_id: number;
  title: string;
  created: string;
  /** The tool that filed it, or null when none said its name, as from the command line. */
  client: string | null;
  /** The task it was found on. */
  discovered_from: { short_id: number; title: string } | null;
}

export interface TriageListResult {
  tasks: Proposal[];
  total: number;
  next_offset: number | null;
}
