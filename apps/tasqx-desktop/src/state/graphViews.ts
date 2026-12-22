import { invoke } from '@tauri-apps/api/core';

import { isTauri } from '../platform';
import { DEFAULT_GRAPH_FILTERS, type GraphFilters, type GraphPins, type GraphRequest } from './graph';

/**
 * Saved graph views: presentation state, not shared data, so they live in
 * `appDataDir()/graph-views.json` on this machine and never in the tasqx
 * store (D160). The file is schema-1 JSON keyed by project and view name.
 *
 * The file itself is the Tauri host's (src-tauri/src/graph_views.rs). Every
 * window of the app shares it, so the host reads, changes and writes it under
 * one lock (D350), and is told which views to put and to remove, never the
 * whole list. What a view IS, and when a file is bad, is decided here, behind
 * `ViewsStorage`, so that runs in a unit test against `MemoryViewsStorage`.
 */

export const VIEWS_SCHEMA = 1;

export interface GraphCamera {
  x: number;
  y: number;
  ratio: number;
  angle: number;
}

export interface GraphView {
  /** The project the view is filed under; null for a view of no one project. */
  project: string | null;
  name: string;
  request: GraphRequest;
  filters: GraphFilters;
  pins: GraphPins;
  camera: GraphCamera | null;
  layout: 'forceatlas2';
}

export interface ViewsFile {
  schema: typeof VIEWS_SCHEMA;
  views: GraphView[];
}

/** What a view is filed under: one with the same project and name is the same view. */
export type ViewKey = Pick<GraphView, 'project' | 'name'>;

/** The views to put in the file and those to take out; every other view stays as the file has it. */
export interface ViewsChange {
  put?: GraphView[];
  remove?: ViewKey[];
}

/** The file seam. Only the host touches the disk; tests hand in `MemoryViewsStorage`. */
export interface ViewsStorage {
  /** The file's text, or null when there is none yet. */
  read(): Promise<string | null>;
  /** Make the change to the file as it is at that moment, atomically, and answer its new text. */
  change(change: ViewsChange): Promise<string>;
  /** Move the file aside if it still says `seen`, start an empty one, and answer the path the old one has now, one no other file had. Null when another window was first. */
  quarantine(seen: string): Promise<string | null>;
}

export function emptyViews(): ViewsFile {
  return { schema: VIEWS_SCHEMA, views: [] };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** One view, rebuilt field by field; anything malformed makes the whole view invalid. */
function viewOf(value: unknown): GraphView | null {
  if (!isRecord(value)) return null;
  const { project, name, request, filters, pins, camera } = value;
  if (typeof name !== 'string' || name.trim() === '') return null;
  if (project !== null && typeof project !== 'string') return null;
  if (!isRecord(request)) return null;
  const select = request['select'] === 'blocked' || request['select'] === 'orphans' ? request['select'] : null;
  // A view that asks a whole-store question has no root; any other needs one.
  if (typeof request['root'] !== 'string' && typeof request['root'] !== 'number' && select === null) return null;
  if (typeof request['depth'] !== 'number' || typeof request['maxNodes'] !== 'number') return null;
  if (!isRecord(pins) || (filters !== undefined && !isRecord(filters))) return null;
  if (camera !== null && camera !== undefined && !isRecord(camera)) return null;
  return {
    project,
    name,
    request: {
      root: typeof request['root'] === 'string' || typeof request['root'] === 'number' ? request['root'] : null,
      select,
      depth: request['depth'],
      maxNodes: request['maxNodes'],
      includeInferred: request['includeInferred'] === true,
      tag: typeof request['tag'] === 'string' ? request['tag'] : null,
      relations: Array.isArray(request['relations'])
        ? request['relations'].filter((r): r is string => typeof r === 'string')
        : [],
    },
    filters: { ...DEFAULT_GRAPH_FILTERS, ...(filters as Partial<GraphFilters> | undefined) },
    pins: pins as GraphPins,
    camera: (camera ?? null) as GraphCamera | null,
    layout: 'forceatlas2',
  };
}

/** Parse a views file, or say why it is not one. */
export function parseViews(text: string): { ok: true; file: ViewsFile } | { ok: false; reason: string } {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (err) {
    return { ok: false, reason: `not JSON (${err instanceof Error ? err.message : String(err)})` };
  }
  if (!isRecord(value)) return { ok: false, reason: 'not a JSON object' };
  if (value['schema'] !== VIEWS_SCHEMA) {
    return { ok: false, reason: `schema ${JSON.stringify(value['schema'] ?? null)}, expected ${VIEWS_SCHEMA}` };
  }
  if (!Array.isArray(value['views'])) return { ok: false, reason: '"views" is not an array' };
  const views: GraphView[] = [];
  for (const [at, raw] of value['views'].entries()) {
    const view = viewOf(raw);
    if (view === null) return { ok: false, reason: `view ${at} is malformed` };
    views.push(view);
  }
  return { ok: true, file: { schema: VIEWS_SCHEMA, views } };
}

export function serializeViews(file: ViewsFile): string {
  return `${JSON.stringify(file, null, 2)}\n`;
}

/** What the file holds, and what the reader must know: a bad one was moved aside, and where to. */
export interface ViewsRead {
  file: ViewsFile;
  notice: string | null;
}

/**
 * Read the views. A missing file is no views; an unreadable or wrong-schema
 * one is moved aside, replaced with an empty valid file, and reported as a
 * recoverable notice — never thrown, so a bad file cannot keep the screen shut.
 */
export async function loadViews(storage: ViewsStorage): Promise<ViewsRead> {
  const text = await storage.read();
  if (text === null) return { file: emptyViews(), notice: null };
  const parsed = parseViews(text);
  if (parsed.ok) return { file: parsed.file, notice: null };
  const movedTo = await storage.quarantine(text);
  if (movedTo === null) return loadViews(storage);
  return {
    file: emptyViews(),
    notice: `Saved graph views could not be read (${parsed.reason}). The file was moved aside to ${movedTo} and a new, empty one started.`,
  };
}

/** The reads and writes of one views file, one at a time: this window's last save is the one that stays. */
const turns = new WeakMap<ViewsStorage, Promise<unknown>>();

function inTurn<T>(storage: ViewsStorage, run: () => Promise<T>): Promise<T> {
  const next = (turns.get(storage) ?? Promise.resolve()).then(run);
  turns.set(storage, next.catch(() => undefined));
  return next;
}

/** `loadViews`, after the writes before it: a screen built while one is out shows the list with it. */
export function readViews(storage: ViewsStorage): Promise<ViewsRead> {
  return inTurn(storage, () => loadViews(storage));
}

/** Change the views file, a bad one moved aside first, which the notice says. Resolves to what it holds then, other windows' views included. */
export function changeViews(storage: ViewsStorage, change: ViewsChange): Promise<ViewsRead> {
  return inTurn(storage, async () => {
    const { notice } = await loadViews(storage);
    const parsed = parseViews(await storage.change(change));
    if (!parsed.ok) throw new Error(parsed.reason);
    return { file: parsed.file, notice };
  });
}

/** What an import of `text` changes, and what it says it did. A file that does not parse changes nothing. */
export function importViews(text: string): { change: ViewsChange; notice: string } {
  const parsed = parseViews(text);
  if (!parsed.ok) return { change: {}, notice: `Nothing imported: ${parsed.reason}.` };
  const { views } = parsed.file;
  return { change: { put: views }, notice: `Imported ${views.length} view${views.length === 1 ? '' : 's'}.` };
}

const sameKey = (a: ViewKey, b: ViewKey): boolean => a.project === b.project && a.name === b.name;

/** The change made to a list: a view that is put replaces the one with its key and goes last. */
export function applyChange(file: ViewsFile, { put = [], remove = [] }: ViewsChange): ViewsFile {
  let views = file.views.filter((view) => !remove.some((key) => sameKey(key, view)));
  for (const view of put) views = [...views.filter((other) => !sameKey(other, view)), view];
  return { ...file, views };
}

/** The Tauri host's three commands (src-tauri/src/graph_views.rs). */
export const tauriViewsStorage: ViewsStorage = {
  read: () => invoke<string | null>('graph_views_read'),
  change: ({ put = [], remove = [] }) =>
    invoke<string>('graph_views_change', { put, remove: remove.map(({ project, name }) => ({ project, name })) }),
  quarantine: (seen) => invoke<string | null>('graph_views_quarantine', { seen }),
};

/** The test double, and what a browser dev build uses: nothing outlives the page. */
export class MemoryViewsStorage implements ViewsStorage {
  quarantined: string[] = [];

  constructor(public text: string | null = null) {}

  async read(): Promise<string | null> {
    return this.text;
  }

  async change(change: ViewsChange): Promise<string> {
    const parsed = this.text === null ? { ok: true as const, file: emptyViews() } : parseViews(this.text);
    if (!parsed.ok) throw new Error(parsed.reason);
    return (this.text = serializeViews(applyChange(parsed.file, change)));
  }

  async quarantine(seen: string): Promise<string | null> {
    if (this.text !== seen) return null;
    this.quarantined.push(seen);
    this.text = serializeViews(emptyViews());
    return `graph-views.json.corrupt-${this.quarantined.length}.bak`;
  }
}

let storage: ViewsStorage = isTauri() ? tauriViewsStorage : new MemoryViewsStorage();

export function viewsStorage(): ViewsStorage {
  return storage;
}

/** Tests swap the storage in; the app never calls this. */
export function setViewsStorage(next: ViewsStorage): void {
  storage = next;
}
