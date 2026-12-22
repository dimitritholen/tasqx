import type { ApiError } from '../api/envelope';

/** The docs that come from files (D357): what an import or a refresh did, in the counts and words the screen says. */

export interface ImportResult {
  imported: number;
  replaced: number;
  unchanged: number;
  docs: { id: string; title: string; source: string | null }[];
  replaced_docs: { id: string; source: string | null; previous_title: string }[];
  /** Links to a file that was read already; only of an import by path. */
  aliases_skipped?: { source: string; via: string[] }[];
}

export interface RefreshResult {
  checked: number;
  refreshed: { id: string; source: string | null }[];
  missing: { id: string; source: string | null; origin_path: string }[];
  /** Read, and not taken: a file without text. A daemon from before it was told apart has none. */
  failed?: { id: string; source: string | null; origin_path: string; reason: string }[];
  unchanged: number;
  rekeyed: { id: string; from: string; to: string }[];
  rekey_blocked: { id: string; from: string; to: string }[];
}

export type FilesDone = { kind: 'import'; path: string; result: ImportResult } | { kind: 'refresh'; result: RefreshResult };

/** What the Memory screen holds of files while it is away. */
export interface MemoryFiles {
  /** What the last import or refresh did, until the reader closes it. */
  done: FilesDone | null;
  /** The checkout the names in a doc are looked for in: no project says where it is, so the reader named it. */
  checkout: string;
}

export const NO_FILES: MemoryFiles = { done: null, checkout: '' };

const linksIn = ({ aliases_skipped }: ImportResult): number => (aliases_skipped ?? []).reduce((sum, { via }) => sum + via.length, 0);

/** `3 added, 1 changed, 4 skipped`. */
export function importCounts(result: ImportResult): string {
  const added = result.imported - result.replaced - result.unchanged;
  return `${added} added, ${result.replaced} changed, ${result.unchanged + linksIn(result)} skipped`;
}

/** Why each file that was skipped was; null with none. */
export function whySkipped(result: ImportResult): string | null {
  const links = linksIn(result);
  const why = [
    result.unchanged > 0 ? `${result.unchanged} already in memory with the same text` : null,
    links > 0 ? `${links} ${links === 1 ? 'is a link' : 'are links'} to a file that was read` : null,
  ].filter((each) => each !== null);
  return why.length === 0 ? null : `Skipped: ${why.join(', ')}.`;
}

export const notTaken = ({ failed }: RefreshResult) => failed ?? [];

export function refreshCounts(result: RefreshResult): string {
  const { checked, refreshed, missing, unchanged } = result;
  if (checked === 0) return 'No document in memory was imported from a file.';
  const kept = notTaken(result).length;
  const files = `${missing.length === 0 ? '' : `, ${missing.length} not found`}${kept === 0 ? '' : `, ${kept} not taken`}`;
  return `${refreshed.length} changed, ${unchanged} the same${files}, of ${checked} from a file.`;
}

/** What a refresh of one doc did. */
export function refreshedOne(result: RefreshResult): string {
  const { refreshed, missing, rekeyed, rekey_blocked } = result;
  const gone = missing[0];
  if (gone !== undefined) return `${plainPath(gone.origin_path)} could not be read. The document stays as it was.`;
  const empty = notTaken(result)[0];
  if (empty !== undefined) return `${plainPath(empty.origin_path)} was not taken: ${empty.reason}. The document stays as it was.`;
  const text = refreshed.length > 0 ? 'The file had changed. The document was given its text.' : 'The file did not change since it was last read, so the text is the same.';
  const [moved, kept] = [rekeyed[0], rekey_blocked[0]];
  if (moved !== undefined) return `${text} Its source is ${moved.to} now.`;
  return kept === undefined ? text : `${text} Its source stays ${kept.from}, because another document has ${kept.to}.`;
}

/** A file as its owner knows it: Windows' own prefix for a long path says nothing to them. */
export const plainPath = (path: string): string => path.replace(/^\\\\\?\\UNC\\/, '\\\\').replace(/^\\\\\?\\/, '');

export interface FailedFile {
  path: string;
  reason: string;
}

/** The files a refused import names; none when it was refused over something else. */
export function failedFiles(error: ApiError | null): FailedFile[] {
  const data = error?.data?.['data'];
  const failed = typeof data === 'object' && data !== null ? (data as { failed?: unknown }).failed : undefined;
  return Array.isArray(failed) ? (failed as FailedFile[]) : [];
}
