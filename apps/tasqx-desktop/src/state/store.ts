import { createContext, useCallback, useContext, useSyncExternalStore } from 'react';

import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type {
  GraphEdgeRow,
  GraphQueryResult,
  Link,
  LinkAddResult,
  LinkListResult,
  MemoryDoc,
  MemoryListResult,
  MemorySearchResult,
  Note,
  NoteListResult,
  NotePromoteResult,
  Project,
  Summary,
  TaskDetail,
  TaskListResult,
  TaskRow,
} from '../api/types';
import {
  applyMemoryFilters,
  DEFAULT_MEMORY_FILTERS,
  MEMORY_PAGE,
  rowFromHit,
  rowFromListRow,
  type MemoryFilters,
  type MemoryResultRow,
} from './memory';
import { noteListParams, NOTES_PAGE, type NoteFilters } from './notes';
import { graphDataOf, graphQueryParams, mergeGraphData, promoteInGraphData } from './graph';
import { draftChanges, newDraft, type EditField, type TaskDraft } from './edit';
import type { GraphData, GraphPins, GraphRequest } from './graph';
import { LiveReads } from './liveReads';
import { OPEN_STATUSES } from './open';

/**
 * Everything the dashboard reads, in one `useSyncExternalStore` store: no
 * library, immutable snapshots, and a `{loading, error}` sub-state per slice
 * so a failed call can keep the data it already had on screen (D160). The
 * store never opens a socket — it holds the ApiClient the connection built and
 * makes the reads the screens ask for.
 */

/** Filter, sort, page and selection — the four things the route query carries. */
export interface RouteState {
  filter: string;
  sort: string[];
  page: number;
  sel: number | null;
}

/** The working set, most urgent first: what the app opens on. */
export const DEFAULT_ROUTE: RouteState = { filter: '@working', sort: ['-urgency'], page: 0, sel: null };

/**
 * How many notes one `task.get` brings back. Without a limit the daemon returns
 * the whole history in one page (D63) and `annotations_next_offset` is always
 * null, so "Show older" would have nothing to show.
 */
export const ANNOTATIONS_PAGE = 20;

/** Data that survives its own failure, plus what the failure was. */
export interface Slice<T> {
  data: T;
  loading: boolean;
  error: ApiError | null;
}

/** `task.list`'s paging answer for the page currently on screen. */
export interface TaskPage {
  total: number;
  offset: number;
  next_offset: number | null;
  store_empty: boolean;
  /** The query these rows answer (`pageKey`), or null when no read put them here. */
  query: string | null;
  /** When they were read, or null for never. */
  at: number | null;
}

/** The counts every screen shows: one report plus what it cannot give. */
export interface SummaryData {
  report: Summary | null;
  blocked: number;
  completed: number;
  /** How many tasks `@working` lists. */
  working: number;
  /** The first open deadline or completion still ahead: when it passes, a count is out of date (D328). */
  nextMoment: string | null;
}

/** The Memory Explorer's results, whichever of `memory.search`/`.list` answered. */
export interface MemoryResults {
  rows: MemoryResultRow[];
  /** The FTS5 expression actually run, or null while browsing (no query). */
  matched: string | null;
  /** An unfiltered, query-less browse that came back with nothing at all. */
  storeEmpty: boolean;
  /** The filters this answer was read with — what a later `runMemoryQuery()` repeats. */
  filters: MemoryFilters;
}

/** What is open in the Memory inspector: a doc, or an annotation on a task. */
export type MemorySelection = { kind: 'doc'; id: string } | { kind: 'annotation'; id: string; taskRef: number } | null;

export interface MemoryDetail {
  doc: MemoryDoc | null;
  task: TaskDetail | null;
  links: Link[];
}

/** `note.list`'s answer for the filters it was read with; null filters before the first read. */
export interface NoteResults {
  notes: Note[];
  total: number;
  /** The `offset` of the page after the loaded ones; null once all are in. */
  nextOffset: number | null;
  filters: NoteFilters | null;
}

/** What the Graph inspector shows: one node or one edge of the loaded neighbourhood. */
export type GraphSelection = { kind: 'node'; id: string } | { kind: 'edge'; id: string } | null;

function idleMemoryDetail(): MemoryDetail {
  return { doc: null, task: null, links: [] };
}

export interface DashboardState {
  route: RouteState;
  projects: Slice<Project[]>;
  tasks: Slice<TaskRow[]>;
  taskPage: TaskPage;
  summary: Slice<SummaryData>;
  selected: Slice<TaskDetail | null>;
  memoryResults: Slice<MemoryResults>;
  memorySelection: MemorySelection;
  memoryDetail: Slice<MemoryDetail>;
  notes: Slice<NoteResults>;
  /** The note open in the inspector, as its last read or write answered it. */
  selectedNote: Note | null;
  /** Why the inspector closed on its own (the open note was removed elsewhere). */
  noteNotice: string | null;
  /** The loaded neighbourhood, merged across expansions; null before the first query. */
  graph: Slice<GraphData | null>;
  /** The request `graph` answers — what an expansion and a reload repeat. */
  graphRequest: GraphRequest | null;
  graphSelection: GraphSelection;
  graphPins: GraphPins;
  /** A node to centre the camera on; `seq` makes a repeat focus a new request. */
  graphFocus: { id: string; seq: number } | null;
  /** Task edits in progress, by short id; nothing but the user drops one. */
  drafts: Record<number, TaskDraft>;
  /** Unsent text of the task pane's other fields, by task and field (D329). */
  paneText: Record<string, PaneText>;
}

/** What someone typed into the pane, and what the thing it edits said when they began. */
export interface PaneText {
  text: string;
  base?: string;
}

/** The slices a call can be in flight on. */
export type SliceKey =
  | 'projects'
  | 'tasks'
  | 'summary'
  | 'selected'
  | 'memoryResults'
  | 'memoryDetail'
  | 'notes'
  | 'graph';

function idle<T>(data: T): Slice<T> {
  return { data, loading: false, error: null };
}

function initialState(): DashboardState {
  return {
    route: DEFAULT_ROUTE,
    projects: idle<Project[]>([]),
    tasks: idle<TaskRow[]>([]),
    taskPage: { total: 0, offset: 0, next_offset: null, store_empty: false, query: null, at: null },
    summary: idle<SummaryData>({ report: null, blocked: 0, completed: 0, working: 0, nextMoment: null }),
    selected: idle<TaskDetail | null>(null),
    memoryResults: idle<MemoryResults>({ rows: [], matched: null, storeEmpty: false, filters: DEFAULT_MEMORY_FILTERS }),
    memorySelection: null,
    memoryDetail: idle<MemoryDetail>(idleMemoryDetail()),
    notes: idle<NoteResults>({ notes: [], total: 0, nextOffset: null, filters: null }),
    selectedNote: null,
    noteNotice: null,
    graph: idle<GraphData | null>(null),
    graphRequest: null,
    graphSelection: null,
    graphPins: {},
    graphFocus: null,
    drafts: {},
    paneText: {},
  };
}

/** A transport hiccup is not an API error; give it a code rather than a string. */
function toApiError(err: unknown): ApiError {
  if (err instanceof ApiError) return err;
  return new ApiError('internal', err instanceof Error ? err.message : String(err));
}

export class DashboardStore {
  private state = initialState();
  private client: ApiClient | null = null;
  private readonly listeners = new Set<() => void>();
  /** What the dashboard's panels and the Charts screen read for themselves (D328). */
  readonly reads = new LiveReads();
  /** Bumped on every Memory Explorer query; a stale answer checks it and drops itself. */
  private memorySeq = 0;
  private readonly readSeq = new Map<'tasks' | 'summary', number>();
  /**
   * The page query and the task last asked of the daemon, answered or not
   * (D307). The route can move while a sync is in flight and no read may
   * leave; what was asked, not where the route is, says a read is still due.
   * A failed read was asked, so it is not asked again by itself. The Notes
   * list keeps its filters here for the same reason (#105).
   */
  readonly asked: { page: string | null; sel: number | null; notes: NoteFilters | null } = {
    page: null,
    sel: null,
    notes: null,
  };
  /** The same guard for `graph.query`: only the newest load or expansion lands. */
  private graphSeq = 0;
  /** The same guard for `note.list`. */
  private notesSeq = 0;

  getState(): DashboardState {
    return this.state;
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** The connection hands its client over when the baseline starts. */
  attach(client: ApiClient | null): void {
    this.client = client;
  }

  getRoute(): RouteState {
    return this.state.route;
  }

  /** The setter the baseline's request set is driven by. */
  setRoute(patch: Partial<RouteState>): void {
    this.set({ route: { ...this.state.route, ...patch } });
  }

  startLoading(key: SliceKey): void {
    this.setSlice(key, { loading: true, error: null });
  }

  /** Keep the data, record what went wrong — never a generic string. */
  fail(key: SliceKey, err: unknown): void {
    this.setSlice(key, { loading: false, error: toApiError(err) });
  }

  setProjects(projects: Project[]): void {
    this.setSlice('projects', { data: projects, loading: false, error: null });
  }

  /**
   * Starts a read of the task page or the counts. Reads overlap when the
   * query changes, or events arrive, faster than the daemon answers; only the
   * newest one's answer may land (D307), or an older empty page would stand in
   * for a newer query and older counts for newer ones.
   */
  beginRead(key: 'tasks' | 'summary'): number {
    const seq = (this.readSeq.get(key) ?? 0) + 1;
    this.readSeq.set(key, seq);
    return seq;
  }

  isLatestRead(key: 'tasks' | 'summary', seq: number): boolean {
    return this.readSeq.get(key) === seq;
  }

  setTasks(result: TaskListResult, offset: number, query: string | null = null): void {
    const { tasks, total, next_offset, store_empty } = result;
    this.set({
      tasks: { data: tasks, loading: false, error: null },
      taskPage: { total, offset, next_offset, store_empty, query, at: Date.now() },
    });
  }

  setSummary(data: SummaryData): void {
    this.setSlice('summary', { data, loading: false, error: null });
  }

  setSelected(detail: TaskDetail | null): void {
    this.setSlice('selected', { data: detail, loading: false, error: null });
  }

  /** The Memory Explorer's own `setTasks`: puts rows on screen without a request. */
  setMemoryResults(data: MemoryResults): void {
    this.setSlice('memoryResults', { data, loading: false, error: null });
  }

  /** Replace one page row in place; a row not on this page is left alone. */
  patchRow(row: TaskRow): void {
    const rows = this.state.tasks.data;
    const at = rows.findIndex((candidate) => candidate.short_id === row.short_id);
    if (at < 0) return;
    const next = [...rows];
    next[at] = row;
    this.setSlice('tasks', { data: next });
  }

  /**
   * Select a task and load its detail. The selection lives in the route, so it
   * survives a resync: the baseline loads whatever `sel` names.
   */
  async selectTask(shortId: number | null): Promise<void> {
    this.setRoute({ sel: shortId });
    this.asked.sel = shortId;
    if (shortId === null) {
      this.setSelected(null);
      return;
    }
    const client = this.client;
    if (client === null) {
      this.fail('selected', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('selected');
    try {
      this.showDetail(await taskGet(client, shortId));
    } catch (err) {
      this.failDetail(shortId, err);
    }
  }

  /** A detail lands only while its own task is the one selected (D307). */
  private showDetail(detail: TaskDetail): void {
    if (this.state.route.sel === detail.short_id) this.setSelected(detail);
  }

  /** So does a failure to read one: it says nothing about the task now open. */
  private failDetail(shortId: number, err: unknown): void {
    if (this.state.route.sel === shortId) this.fail('selected', err);
    const draft = this.state.drafts[shortId];
    if (draft !== undefined && toApiError(err).code === 'not_found') this.setDraft(shortId, { ...draft, gone: true });
  }

  /**
   * Re-read the open task after an event that may have changed or removed it.
   * A task that only left the list still answers and stays open; one that no
   * longer exists is said to be gone (D307). Any other failure keeps the copy
   * on screen: the connection has its own word for a daemon it cannot reach.
   */
  async revalidateOpen(shortId: number): Promise<void> {
    try {
      await this.refetchTask(shortId);
    } catch (err) {
      if (toApiError(err).code === 'not_found') this.failDetail(shortId, err);
    }
  }

  /** Append the next page of notes, oldest page last, as "Show older" asks. */
  async loadOlderAnnotations(): Promise<void> {
    const current = this.state.selected.data;
    const client = this.client;
    if (current === null || client === null || current.annotations_next_offset === null) return;
    this.startLoading('selected');
    try {
      const next = await taskGet(client, current.short_id, current.annotations_next_offset);
      // A copy read meanwhile has its own first page; this one no longer follows it.
      if (this.state.selected.data !== current) return;
      this.showDetail({ ...next, annotations: [...current.annotations, ...next.annotations] });
    } catch (err) {
      this.failDetail(current.short_id, err);
    }
  }

  /**
   * Re-read one task. Its row takes the answer, and the inspector too if it
   * shows this task by then. Throws what the daemon said.
   */
  async refetchTask(shortId: number): Promise<void> {
    const client = this.client;
    if (client === null) return;
    // As many notes as the pane has loaded: a refresh must not fold away the
    // older ones someone is reading or editing (D329).
    const open = this.state.selected.data;
    const loaded = open?.short_id === shortId ? open.annotations.length : 0;
    const detail = await taskGet(client, shortId, undefined, Math.max(ANNOTATIONS_PAGE, loaded));
    this.patchRow(detail);
    this.showDetail(detail);
  }

  /** Open an editor on the selected task, as last read; an existing draft is kept. */
  editTask(shortId: number): void {
    const task = this.state.selected.data;
    if (task === null || task.short_id !== shortId || this.state.drafts[shortId] !== undefined) return;
    this.setDraft(shortId, newDraft(task));
  }

  /** Keep, or with null drop, one pane field's text. */
  setPaneText(key: string, value: PaneText | null): void {
    const paneText = { ...this.state.paneText };
    if (value === null) delete paneText[key];
    else paneText[key] = value;
    this.set({ paneText });
  }

  setDraftValue(shortId: number, field: EditField, value: string): void {
    const draft = this.state.drafts[shortId];
    if (draft !== undefined) this.setDraft(shortId, { ...draft, values: { ...draft.values, [field]: value } });
  }

  discardDraft(shortId: number): void {
    const drafts = { ...this.state.drafts };
    delete drafts[shortId];
    this.set({ drafts });
  }

  /** Reload: let the draft go and show the server's copy. */
  async reloadDraft(shortId: number): Promise<void> {
    this.discardDraft(shortId);
    await this.refetchTask(shortId).catch((err: unknown) => this.failDetail(shortId, err));
  }

  /**
   * `task.modify` with the fields the user moved and, where the daemon takes
   * it, `expected_rev` — the draft's own base unless the user chose to write
   * over the revision the conflict showed them. Only a success drops the
   * draft and moves the task (re-read, never patched from the draft); any
   * refusal keeps every keystroke and records the daemon's words.
   */
  async saveDraft(shortId: number, overRev?: number): Promise<void> {
    const draft = this.state.drafts[shortId];
    if (draft === undefined || draft.saving) return;
    const set = draftChanges(draft);
    if (Object.keys(set).length === 0) {
      this.discardDraft(shortId);
      return;
    }
    this.setDraft(shortId, { ...draft, saving: true, error: null });
    try {
      const client = this.requireClient();
      await client.request('task.modify', {
        ref: shortId,
        set,
        ...(client.supportsParam('task.modify', 'expected_rev') ? { expected_rev: overRev ?? draft.baseRev } : {}),
      });
    } catch (err) {
      const error = toApiError(err);
      const current = this.state.drafts[shortId];
      if (current === undefined) return;
      this.setDraft(shortId, {
        ...current,
        saving: false,
        error,
        conflict: current.conflict || error.code === 'conflict',
        gone: error.code === 'not_found',
      });
      // Show what the server holds now, or learn that it holds nothing.
      if (error.code === 'conflict' || error.code === 'not_found') {
        await this.refetchTask(shortId).catch((refetch: unknown) => this.failDetail(shortId, refetch));
      }
      return;
    }
    this.discardDraft(shortId);
    await this.refetchTask(shortId).catch((err: unknown) => this.failDetail(shortId, err));
  }

  /**
   * One write that takes no `expected_rev` (start, stop, done, reopen, a
   * check, a note, a blocker), then a re-read of the task. Throws what the
   * daemon said of the write so the caller can show it verbatim. A failed
   * re-read is not a failed write: said as one, it would be sent again (D329).
   */
  taskAction<T = unknown>(shortId: number, method: string, params: Record<string, unknown> = {}): Promise<T> {
    return this.linkAction<T>(shortId, method, { ref: shortId, ...params });
  }

  /** `taskAction` for a write that names its ends itself and takes no `ref`: `link.add`, `link.remove`. */
  async linkAction<T = unknown>(shortId: number, method: string, params: Record<string, unknown>): Promise<T> {
    const client = this.requireClient();
    try {
      return await client.request<T>(method, params);
    } finally {
      // After a refusal too: `not_found` and `conflict` mean the pane is behind.
      await this.revalidateOpen(shortId);
    }
  }

  /**
   * `taskAction` against the copy on screen: where the daemon takes one, the
   * write carries that copy's revision, so what changed after the reader
   * decided refuses it instead of being written over (D329). The revision is
   * the whole task's, so a refusal can be about something else on it: a newer
   * copy that `same` still holds for is written to without asking.
   */
  async guardedAction<T = unknown>(
    task: TaskDetail,
    method: string,
    params: Record<string, unknown> = {},
    same: (now: TaskDetail) => boolean = () => false,
  ): Promise<T> {
    let read = task;
    for (;;) {
      const guard = this.client?.supportsParam(method, 'expected_rev') === true ? { expected_rev: read._rev } : {};
      try {
        return await this.taskAction<T>(task.short_id, method, { ...params, ...guard });
      } catch (err) {
        const now = this.state.selected.data;
        const newer = now !== null && now.id === task.id && now._rev > read._rev;
        if (!(err instanceof ApiError) || err.code !== 'conflict' || !newer || !same(now)) throw err;
        read = now;
      }
    }
  }

  /** `task.add`; the caller selects the new task, events bring it onto the page. */
  createTask(fields: Record<string, unknown>): Promise<{ short_id: number }> {
    return this.requireClient().request<{ short_id: number }>('task.add', fields);
  }

  /**
   * The Memory Explorer's one read: `memory.search` when there is a query,
   * `memory.list` (docs only) to browse. A response whose `memorySeq` has
   * moved on is a superseded request — the screen already asked again — and
   * is dropped rather than stomping the newer answer (D160's debounce rule).
   */
  async runMemoryQuery(filters: MemoryFilters): Promise<void> {
    const seq = ++this.memorySeq;
    const client = this.client;
    if (client === null) {
      this.fail('memoryResults', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('memoryResults');
    try {
      const query = filters.query.trim();
      let rows: MemoryResultRow[];
      let matched: string | null = null;
      let storeEmpty = false;
      if (query === '') {
        if (filters.kind === 'annotation') {
          // Annotations have no browser of their own: they surface only from
          // a search hit, so there is nothing to list without a query.
          rows = [];
        } else {
          const result = await client.request<MemoryListResult>('memory.list', {
            limit: MEMORY_PAGE,
            offset: 0,
            ...(filters.project !== null ? { project: filters.project } : {}),
            ...(filters.standing !== 'all' ? { standing: filters.standing === 'standing' } : {}),
          });
          rows = result.docs.map(rowFromListRow);
          storeEmpty = result.total === 0 && filters.project === null && filters.standing === 'all';
        }
      } else {
        const result = await client.request<MemorySearchResult>('memory.search', {
          query,
          limit: MEMORY_PAGE,
          ...(filters.project !== null ? { project: filters.project } : {}),
        });
        rows = result.hits.map(rowFromHit);
        matched = result.matched;
      }
      if (seq !== this.memorySeq) return;
      this.setSlice('memoryResults', {
        data: { rows: applyMemoryFilters(rows, filters), matched, storeEmpty, filters },
        loading: false,
        error: null,
      });
    } catch (err) {
      if (seq !== this.memorySeq) return;
      this.fail('memoryResults', err);
    }
  }

  /** Repeat the last query this slice ran with — what an edit's `onChanged` calls. */
  reloadMemoryResults(): Promise<void> {
    return this.runMemoryQuery(this.state.memoryResults.data.filters);
  }

  /** Read a memory doc whole, plus its explicit backlinks (best-effort). */
  async selectMemoryDoc(id: string): Promise<void> {
    this.set({ memorySelection: { kind: 'doc', id } });
    const client = this.client;
    if (client === null) {
      this.fail('memoryDetail', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('memoryDetail');
    try {
      const doc = await client.request<MemoryDoc>('memory.get', { id });
      const links = await this.readLinks(client, `memory:${id}`);
      this.setSlice('memoryDetail', { data: { doc, task: null, links }, loading: false, error: null });
    } catch (err) {
      this.fail('memoryDetail', err);
    }
  }

  /** Read an annotation's owning task, plus the annotation's own backlinks. */
  async selectMemoryAnnotation(id: string, taskRef: number): Promise<void> {
    this.set({ memorySelection: { kind: 'annotation', id, taskRef } });
    const client = this.client;
    if (client === null) {
      this.fail('memoryDetail', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('memoryDetail');
    try {
      const task = await taskGet(client, taskRef);
      const links = await this.readLinks(client, `annotation:${id}`);
      this.setSlice('memoryDetail', { data: { doc: null, task, links }, loading: false, error: null });
    } catch (err) {
      this.fail('memoryDetail', err);
    }
  }

  clearMemorySelection(): void {
    this.set({ memorySelection: null, memoryDetail: idle(idleMemoryDetail()) });
  }

  /** Append the next page of the open annotation's owning task's notes. */
  async loadOlderMemoryAnnotations(): Promise<void> {
    const current = this.state.memoryDetail.data.task;
    const client = this.client;
    if (current === null || client === null || current.annotations_next_offset === null) return;
    this.startLoading('memoryDetail');
    try {
      const next = await taskGet(client, current.short_id, current.annotations_next_offset);
      const merged = { ...next, annotations: [...current.annotations, ...next.annotations] };
      this.setSlice('memoryDetail', { data: { ...this.state.memoryDetail.data, task: merged }, loading: false, error: null });
    } catch (err) {
      this.fail('memoryDetail', err);
    }
  }

  /** `memory.add`; the caller re-runs its query to bring the new doc into view. */
  addMemoryDoc(fields: { title: string; body: string; source?: string; project?: string; standing?: boolean }): Promise<MemoryDoc> {
    if (this.client === null) {
      throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    }
    return this.client.request<MemoryDoc>('memory.add', fields);
  }

  /** `memory.remove`; clears the selection if the removed doc was open. */
  async removeMemoryDoc(id: string): Promise<void> {
    if (this.client === null) {
      throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    }
    await this.client.request('memory.remove', { id });
    if (this.state.memorySelection?.kind === 'doc' && this.state.memorySelection.id === id) {
      this.clearMemorySelection();
    }
  }

  /** `annotation.add` on the open annotation's owning task, then re-reads it. */
  async addMemoryAnnotation(taskRef: number, body: string): Promise<void> {
    if (this.client === null) {
      throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    }
    await this.client.request('annotation.add', { ref: taskRef, body });
    await this.refreshMemoryTask(taskRef);
  }

  /** `annotation.remove`; the task re-read shows the tombstone (D113) in its place. */
  async removeMemoryAnnotation(taskRef: number, annotationId: string): Promise<void> {
    if (this.client === null) {
      throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    }
    await this.client.request('annotation.remove', { ref: taskRef, annotation_id: annotationId });
    await this.refreshMemoryTask(taskRef);
  }

  /** `note.list` for the Notes screen; a superseded answer drops itself, as runMemoryQuery's does. */
  async runNotesQuery(filters: NoteFilters, limit = NOTES_PAGE): Promise<void> {
    const seq = ++this.notesSeq;
    this.asked.notes = filters;
    const client = this.client;
    if (client === null) {
      this.fail('notes', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('notes');
    try {
      const result = await client.request<NoteListResult>('note.list', noteListParams(filters, 0, limit));
      if (seq !== this.notesSeq) return;
      this.setSlice('notes', {
        data: { notes: result.notes, total: result.total, nextOffset: result.next_offset, filters },
        loading: false,
        error: null,
      });
    } catch (err) {
      if (seq !== this.notesSeq) return;
      this.fail('notes', err);
      return;
    }
    await this.refreshOpenNote(client);
  }

  /** The next `note.list` page, appended; a reload or a new filter meanwhile drops it. */
  async loadMoreNotes(): Promise<void> {
    const { filters, nextOffset } = this.state.notes.data;
    const client = this.client;
    if (filters === null || nextOffset === null || client === null) return;
    const seq = this.notesSeq;
    this.startLoading('notes');
    try {
      const result = await client.request<NoteListResult>('note.list', noteListParams(filters, nextOffset));
      if (seq !== this.notesSeq) return;
      const current = this.state.notes.data;
      // A note added between pages shifts the offset, so the next page can
      // repeat a row; a row skipped after a removal is set right by the next reload.
      const held = new Set(current.notes.map((note) => note.id));
      const added = result.notes.filter((note) => !held.has(note.id));
      this.setSlice('notes', {
        data: { ...current, notes: [...current.notes, ...added], total: result.total, nextOffset: result.next_offset },
        loading: false,
        error: null,
      });
    } catch (err) {
      if (seq !== this.notesSeq) return;
      this.fail('notes', err);
    }
  }

  /**
   * The open note follows a newer copy of itself, so another session's edit
   * shows and its `expected_rev` stays current: from the list when the list
   * holds it, else from `note.get`. Gone is a notice, not an error. An older
   * copy (a read that raced a write) is ignored.
   */
  private async refreshOpenNote(client: ApiClient): Promise<void> {
    const open = this.state.selectedNote;
    if (open === null) return;
    let fresh = this.state.notes.data.notes.find((note) => note.id === open.id);
    if (fresh === undefined) {
      try {
        fresh = await client.request<Note>('note.get', { id: open.id });
      } catch (err) {
        if (this.state.selectedNote?.id !== open.id) return;
        if (err instanceof ApiError && err.code === 'not_found') {
          this.set({ selectedNote: null, noteNotice: `Note #${open.short_id} is gone: it was removed elsewhere.` });
        }
        return;
      }
    }
    const now = this.state.selectedNote;
    if (now !== null && now.id === fresh.id && fresh._rev > now._rev) this.set({ selectedNote: fresh });
  }

  /**
   * Repeat the last `note.list` asked for, every loaded page in one read from
   * the top, so a write after Load more keeps the user's place; nothing before
   * a first read. The last one asked, not answered: a newer Show or search may
   * still be out, and this read supersedes it (#105).
   */
  async reloadNotes(): Promise<void> {
    const filters = this.asked.notes;
    const { filters: answered, notes } = this.state.notes.data;
    if (filters === null) return;
    await this.runNotesQuery(filters, filters === answered ? Math.max(NOTES_PAGE, notes.length) : NOTES_PAGE);
  }

  selectNote(note: Note | null): void {
    this.set({ selectedNote: note, noteNotice: null });
  }

  async addNote(body: string): Promise<Note> {
    const note = await this.requireClient().request<Note>('note.add', { body });
    await this.reloadNotes();
    return note;
  }

  /** Archive or unarchive, pinned to the revision on screen (D75). */
  async setNoteStatus(note: Note, status: Note['status']): Promise<void> {
    const updated = await this.requireClient().request<Note>('note.update', {
      id: note.id,
      status,
      expected_rev: note._rev,
    });
    this.set({ selectedNote: updated });
    await this.reloadNotes();
  }

  async promoteNote(note: Note, to: 'task' | 'memory'): Promise<NotePromoteResult> {
    const result = await this.requireClient().request<NotePromoteResult>('note.promote', {
      id: note.id,
      to,
      expected_rev: note._rev,
    });
    this.set({ selectedNote: result.note });
    await this.reloadNotes();
    return result;
  }

  async removeNote(note: Note): Promise<void> {
    await this.requireClient().request('note.remove', { id: note.id });
    if (this.state.selectedNote?.id === note.id) this.set({ selectedNote: null });
    await this.reloadNotes();
  }

  private async refreshMemoryTask(taskRef: number): Promise<void> {
    const current = this.state.memoryDetail.data;
    if (this.client === null || current.task === null || current.task.short_id !== taskRef) return;
    const task = await taskGet(this.client, taskRef);
    this.setSlice('memoryDetail', { data: { ...current, task }, loading: false, error: null });
  }

  /**
   * Open a fresh neighbourhood: one `graph.query`, replacing what was loaded.
   * Pins and selection belong to the old graph unless the caller keeps them.
   */
  async loadGraph(request: GraphRequest, keep: { pins?: GraphPins } = {}): Promise<void> {
    const seq = ++this.graphSeq;
    this.set({ graphRequest: request, graphSelection: null, graphPins: keep.pins ?? {} });
    const client = this.client;
    if (client === null) {
      this.fail('graph', new ApiError('transport_unavailable', 'transport unavailable: not connected'));
      return;
    }
    this.startLoading('graph');
    try {
      const result = await client.request<GraphQueryResult>('graph.query', graphQueryParams(request));
      if (seq !== this.graphSeq) return;
      this.setSlice('graph', { data: graphDataOf(result), loading: false, error: null });
    } catch (err) {
      if (seq !== this.graphSeq) return;
      this.fail('graph', err);
    }
  }

  reloadGraph(): Promise<void> {
    const request = this.state.graphRequest;
    return request === null ? Promise.resolve() : this.loadGraph(request, { pins: this.state.graphPins });
  }

  /** Re-query one hop from a node, with the current request's filters, and merge. */
  async expandGraphNode(id: string): Promise<void> {
    const request = this.state.graphRequest;
    const client = this.client;
    if (request === null || client === null || this.state.graph.data === null) return;
    const seq = ++this.graphSeq;
    this.startLoading('graph');
    try {
      const result = await client.request<GraphQueryResult>(
        'graph.query',
        graphQueryParams({ ...request, root: id, select: null, depth: 1 }),
      );
      const current = this.state.graph.data;
      if (seq !== this.graphSeq || current === null) return;
      this.setSlice('graph', { data: mergeGraphData(current, result), loading: false, error: null });
    } catch (err) {
      if (seq !== this.graphSeq) return;
      this.fail('graph', err);
    }
  }

  selectGraph(selection: GraphSelection): void {
    this.set({ graphSelection: selection });
  }

  focusGraphNode(id: string): void {
    this.set({ graphSelection: { kind: 'node', id }, graphFocus: { id, seq: (this.state.graphFocus?.seq ?? 0) + 1 } });
  }

  /** Pin where the node stands now, or unpin. */
  toggleGraphPin(id: string): void {
    const pins = { ...this.state.graphPins };
    if (id in pins) delete pins[id];
    else pins[id] = null;
    this.set({ graphPins: pins });
  }

  setGraphPins(pins: GraphPins): void {
    this.set({ graphPins: pins });
  }

  /**
   * Promote an inferred edge to an explicit link (D160): `link.add` with the
   * `from` endpoint's last-read `_rev` as `expected_rev` where that endpoint
   * has one (a task or a memory doc), read immediately before so a stale page
   * cannot write over a concurrent change. The inferred edge is replaced by
   * the structural one the server now stores. Throws the API's error as-is.
   */
  async promoteGraphEdge(edgeId: string, relation: string): Promise<LinkAddResult> {
    const client = this.client;
    const data = this.state.graph.data;
    if (client === null || data === null) {
      throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    }
    const edge = data.edges.find((candidate) => candidate.id === edgeId);
    if (edge === undefined || edge.kind !== 'inferred') {
      throw new ApiError('bad_request', `desktop client: ${edgeId} is not an inferred edge on screen`);
    }
    const rev = await this.nodeRev(client, edge.from);
    const link = await client.request<LinkAddResult>('link.add', {
      from: edge.from,
      to: edge.to,
      relation,
      ...(rev !== null && client.supportsParam('link.add', 'expected_rev') ? { expected_rev: rev } : {}),
    });
    const structural: GraphEdgeRow = {
      id: `link:${link.id}`,
      from: link.from,
      to: link.to,
      relation: link.relation,
      kind: 'structural',
      confidence: null,
      source: 'links',
    };
    const current = this.state.graph.data;
    if (current !== null) {
      this.set({
        graph: { ...this.state.graph, data: promoteInGraphData(current, edgeId, structural) },
        graphSelection: { kind: 'edge', id: structural.id },
      });
    }
    return link;
  }

  /** The `_rev` of a task or memory node, or null for a kind that carries none. */
  private async nodeRev(client: ApiClient, nodeId: string): Promise<number | null> {
    const [type, id] = splitNodeId(nodeId);
    if (type === 'task') {
      return (await client.request<TaskDetail>('task.get', { ref: id, annotations_limit: 1 }))._rev;
    }
    if (type === 'memory') return (await client.request<MemoryDoc>('memory.get', { id }))._rev;
    return null;
  }

  /** A task's short id from its uuid — what the Tasks screen's route selects by. */
  async taskShortId(uuid: string): Promise<number | null> {
    if (this.client === null) return null;
    return (await this.client.request<TaskDetail>('task.get', { ref: uuid, annotations_limit: 1 })).short_id;
  }

  /** A link's endpoints may not support it yet (D160); a failed read is just no backlinks. */
  private async readLinks(client: ApiClient, ref: string): Promise<Link[]> {
    try {
      const result = await client.request<LinkListResult>('link.list', { ref, limit: 20 });
      return result.links;
    } catch {
      return [];
    }
  }

  private requireClient(): ApiClient {
    if (this.client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return this.client;
  }

  private setDraft(shortId: number, draft: TaskDraft): void {
    this.set({ drafts: { ...this.state.drafts, [shortId]: draft } });
  }

  private setSlice<K extends SliceKey>(key: K, patch: Partial<DashboardState[K]>): void {
    this.set({ [key]: { ...this.state[key], ...patch } } as Partial<DashboardState>);
  }

  private set(patch: Partial<DashboardState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of [...this.listeners]) listener();
  }
}

/** `task:<uuid>` → `['task', '<uuid>']`. */
export function splitNodeId(nodeId: string): [string, string] {
  const at = nodeId.indexOf(':');
  return at < 0 ? ['', nodeId] : [nodeId.slice(0, at), nodeId.slice(at + 1)];
}

/** The one `task.get` shape everything uses, so paging stays consistent. */
function taskGet(client: ApiClient, shortId: number, annotationsOffset?: number, limit = ANNOTATIONS_PAGE): Promise<TaskDetail> {
  return client.request<TaskDetail>('task.get', {
    ref: shortId,
    annotations_limit: limit,
    ...(annotationsOffset === undefined ? {} : { annotations_offset: annotationsOffset }),
  });
}

export function selectRow(state: DashboardState, shortId: number): TaskRow | undefined {
  return state.tasks.data.find((row) => row.short_id === shortId);
}

/** A loaded row by its uuid, the way an event names its entity. */
export function selectRowById(state: DashboardState, id: string): TaskRow | undefined {
  return state.tasks.data.find((row) => row.id === id);
}

/** The six summary cards, derived from the one summary slice. */
export interface Cards {
  /** Neither finished, dropped nor a proposal: what `OPEN_FILTER` lists, running tasks included. */
  open: number;
  active: number;
  overdue: number;
  blocked: number;
  /** Proposals in triage (D238), outside `open`. */
  triage: number;
  completed: number;
  /** The working set: what the Tasks link opens. */
  working: number;
}

function groupCount(summary: Summary | null, status: string): number {
  return summary?.groups.find((group) => group.status === status)?.count ?? 0;
}

export function selectCards(state: Pick<DashboardState, 'summary'>): Cards {
  const { report, blocked, completed, working } = state.summary.data;
  return {
    open: OPEN_STATUSES.reduce((sum, status) => sum + groupCount(report, status), 0),
    active: groupCount(report, 'active'),
    overdue: (report?.groups ?? []).reduce((sum, group) => sum + (group.overdue ?? 0), 0),
    blocked,
    triage: groupCount(report, 'triage'),
    completed,
    working,
  };
}

export const StoreContext = createContext<DashboardStore | null>(null);

/** The store as a React snapshot, plus the store itself for the actions. */
export function useStore(): { state: DashboardState; store: DashboardStore } {
  const store = useContext(StoreContext);
  if (store === null) throw new Error('useStore needs a StoreContext provider');
  const subscribe = useCallback((onChange: () => void) => store.subscribe(onChange), [store]);
  const getState = useCallback(() => store.getState(), [store]);
  return { state: useSyncExternalStore(subscribe, getState, getState), store };
}
