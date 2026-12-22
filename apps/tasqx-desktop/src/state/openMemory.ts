import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { GraphQueryResult, Link, LinkListResult, MemoryDoc, TaskDetail } from '../api/types';
import { idleMemoryDetail } from './initialState';
import type { FilesDone, MemoryFiles, RefreshResult } from './memoryFiles';
import { splitNodeId } from './nodeId';
import { ANNOTATIONS_PAGE } from './openTask';
import { ReadOrder } from './readOrder';
import { idle, landed } from './slice';
import type { DashboardState, MemoryDetail } from './store';

type Selection = NonNullable<DashboardState['memorySelection']>;

/** What a doc is written with; a null project is every project. */
export interface DocFields {
  title: string;
  body: string;
  project?: string | null;
  standing?: boolean;
}

/** What `memory.update` answers of the doc as it is now. */
export interface DocChanged {
  _rev: number;
  warnings?: string[];
}

/** What the open item reads and changes of the store. */
export interface MemoryHost {
  read: () => DashboardState;
  client: () => ApiClient | null;
  set: (patch: Partial<DashboardState>) => void;
}

/** The explicit links of an item, or null when they could not be read: an endpoint may not have them yet (D160). */
async function readLinks(client: ApiClient, ref: string): Promise<Link[] | null> {
  try {
    return (await client.request<LinkListResult>('link.list', { ref, limit: 20 })).links;
  } catch {
    return null;
  }
}

/** The task an annotation is on now, when that is not `task`; null for one that is still there, is removed or cannot be asked about. */
async function movedFrom(client: ApiClient, task: TaskDetail, annotation: string): Promise<MemoryDetail['movedTo']> {
  if (task.annotations.some(({ id }) => id === annotation) || !client.supports('graph.query')) return null;
  try {
    const query = { root: `annotation:${annotation}`, depth: 1, relation_types: ['has_annotation'] };
    const { nodes } = await client.request<GraphQueryResult>('graph.query', query);
    const owner = nodes.find(({ type }) => type === 'task');
    if (owner === undefined || owner.short_id === null || splitNodeId(owner.id)[1] === task.id) return null;
    return { shortId: owner.short_id, title: owner.label };
  } catch {
    return null;
  }
}

/**
 * What is open beside the Memory list: a document, or the task an annotation
 * is on. Every read of it, the first, one after an event or a write and
 * "Show older", asks for all of it and is held to `ReadOrder` (D350). Text
 * typed for a task that is gone has nothing to go to, and is the reader's to
 * copy or let go (D329).
 */
export class OpenMemory {
  private readonly order = new ReadOrder();
  /** The selection that `memoryDetail` holds the answer for; until it is read, what was open before stands there. */
  private shownFor: Selection | null = null;
  /** How many annotations were asked for, so that a refresh which overtakes "Show older" brings those too. */
  private size = ANNOTATIONS_PAGE;
  /** The number of the read that is owed: any that left before it may not have what changed while the screen was away. */
  private owed: number | null = null;

  constructor(private readonly host: MemoryHost) {}

  /** Another store is open (D336), or nothing is: no read on its way lands. */
  forget(): void {
    this.order.drop();
    this.shownFor = null;
    this.size = ANNOTATIONS_PAGE;
  }

  clear(): void {
    this.forget();
    this.host.set({ memorySelection: null, memoryDetail: idle(idleMemoryDetail()) });
  }

  async open(selection: Selection): Promise<void> {
    if (this.isAway()) return this.defer(selection);
    this.forget();
    this.host.set({ memorySelection: selection });
    this.detail({ loading: true, error: null });
    await this.read((error) => this.failed(selection, error));
  }

  /** Read it again behind the screen. Nobody is told that this failed, only that the item is gone. */
  async refresh(): Promise<void> {
    await this.read((error) => error.code === 'not_found' && this.host.read().memoryDetail.error === null && this.gone());
  }

  /** The daemon cannot be asked now (#299): what was read of this very item stays, of another there is nothing to show until `catchUp`. */
  private defer(selection: Selection): void {
    if (selection.kind === this.shownFor?.kind && selection.id === this.shownFor.id) return;
    this.forget();
    this.host.set({ memorySelection: selection, memoryDetail: idle(idleMemoryDetail()) });
  }

  private isAway(): boolean {
    return this.host.client()?.paused === true;
  }

  /** The screen is opened again, or live again: read what changed while it was away, after the read that is still out. */
  catchUp(): void {
    const { memorySelection: selection, memoryDetail } = this.host.read();
    if (memoryDetail.loading) this.owed = this.order.begin();
    else if (selection !== null && selection !== this.shownFor) void this.open(selection);
    else void this.refresh();
  }

  /** The screen is left: the read that is owed is for the next time it is opened. */
  leave(): void {
    this.owed = null;
  }

  /** One more page of the task's notes. */
  async loadOlder(): Promise<void> {
    const { task } = this.host.read().memoryDetail.data;
    if (task === null || task.annotations_next_offset === null) return;
    this.size = task.annotations.length + ANNOTATIONS_PAGE;
    this.detail({ loading: true, error: null });
    await this.read((error) => this.detail({ loading: false, error }));
  }

  /** `annotation.add`. It is saved once this resolves; the read after it goes on. Refused for a task that is gone, it says so. */
  async annotate(task: string, body: string): Promise<void> {
    try {
      await this.client().request('annotation.add', { ref: task, body });
    } catch (err) {
      if (toApiError(err).code === 'not_found' && this.isOn(task)) this.gone();
      throw err;
    }
    if (this.isOn(task)) void this.refresh();
  }

  /** `annotation.remove`; the task re-read shows the tombstone (D113) in its place. Refused as not there, the task may be gone: it is read to tell. */
  async removeAnnotation(task: string, annotationId: string): Promise<void> {
    try {
      await this.client().request('annotation.remove', { ref: task, annotation_id: annotationId });
    } catch (err) {
      if (toApiError(err).code === 'not_found' && this.isOn(task)) await this.refresh();
      throw err;
    }
    if (this.isOn(task)) await this.refresh();
  }

  /** `memory.add`. */
  add(fields: DocFields): Promise<MemoryDoc> {
    return this.client().request<MemoryDoc>('memory.add', { ...fields });
  }

  /** `memory.remove`; clears the selection if the removed doc was open. */
  async remove(id: string): Promise<void> {
    await this.client().request('memory.remove', { id });
    if (this.isOnDoc(id)) this.clear();
  }

  /** `memory.update` of the revision that was read. The doc is read again before this resolves, and also when it turns out to have changed or gone. */
  async change(id: string, rev: number, changes: Partial<DocFields>): Promise<DocChanged> {
    try {
      const changed = await this.client().request<DocChanged>('memory.update', { id, ...changes, expected_rev: rev });
      if (this.isOnDoc(id)) await this.refresh();
      return changed;
    } catch (err) {
      const { code } = toApiError(err);
      if ((code === 'conflict' || code === 'not_found') && this.isOnDoc(id)) await this.refresh();
      throw err;
    }
  }

  /** Keep what the last import or refresh did, or the checkout that was named. */
  files(patch: Partial<MemoryFiles>): void {
    this.host.set({ memoryFiles: { ...this.host.read().memoryFiles, ...patch } });
  }

  /** `memory.import` of a folder or a file that the daemon reads itself (D357). */
  async importPath(path: string, project: string): Promise<void> {
    await this.fromFiles(async (client) => {
      const params = { path, ...(project === '' ? {} : { project }) };
      return { kind: 'import', path, result: await client.request('memory.import', params) };
    });
  }

  /** `memory.refresh` of every doc that came from a file. */
  async refreshAll(): Promise<void> {
    await this.fromFiles(async (client) => ({ kind: 'refresh', result: await client.request('memory.refresh') }));
  }

  /** `memory.refresh` of one doc. */
  async refreshDoc(id: string): Promise<RefreshResult> {
    const result = await this.client().request<RefreshResult>('memory.refresh', { id });
    if (this.isOnDoc(id)) await this.refresh();
    return result;
  }

  /** What it did is said over the list, unless another store is open by then. */
  private async fromFiles(run: (client: ApiClient) => Promise<FilesDone>): Promise<void> {
    const { owner } = this.host.read();
    this.files({ done: null });
    const done = await run(this.client());
    if (this.host.read().owner !== owner) return;
    this.files({ done });
    // It can tie the open doc to a file without a new revision, and then no event tells.
    void this.refresh();
  }

  /** Read what is selected and show the answer, unless a later read was first. Only "it is gone" is a failure that overtakes earlier reads: any other says nothing of the item. */
  private async read(failed: (error: ApiError) => void): Promise<void> {
    const { memorySelection: selection } = this.host.read();
    if (selection === null) return;
    const read = this.order.begin();
    try {
      const data = await this.ask(selection);
      if (!this.order.land(read)) return;
      this.shownFor = selection;
      this.detail(landed(data));
    } catch (err) {
      const error = toApiError(err);
      const shown = error.code === 'not_found' ? this.order.land(read) : !this.order.isOvertaken(read);
      if (shown) failed(error);
    }
    this.settle();
  }

  /** Send the read that is owed, unless a later one landed or something else is open. */
  private settle(): void {
    if (this.owed === null || this.host.read().memoryDetail.loading) return;
    const isMet = this.order.isOvertaken(this.owed);
    this.owed = null;
    if (!isMet) void this.refresh();
  }

  private async ask(selection: Selection): Promise<MemoryDetail> {
    const client = this.client();
    const held = this.held();
    if (selection.kind === 'doc') {
      const doc = await client.request<MemoryDoc>('memory.get', { id: selection.id });
      return { doc, task: null, links: (await readLinks(client, `memory:${doc.id}`)) ?? held.links };
    }
    // By its uuid once it is known: its number may be another task's by now (D329).
    const ref = held.task?.id ?? selection.taskRef;
    const size = Math.max(this.size, held.task?.annotations.length ?? 0);
    const task = await client.request<TaskDetail>('task.get', { ref, annotations_limit: size });
    const movedTo = await movedFrom(client, task, selection.id);
    return { doc: null, task, movedTo, links: (await readLinks(client, `annotation:${selection.id}`)) ?? held.links };
  }

  /** What was read of the selection; nothing while its first read is out. */
  private held(): MemoryDetail {
    const { memorySelection, memoryDetail } = this.host.read();
    return memorySelection !== null && memorySelection === this.shownFor ? memoryDetail.data : idleMemoryDetail();
  }

  /** Whether what is open is on this task, by its uuid. */
  private isOn(task: string): boolean {
    return this.held().task?.id === task;
  }

  private isOnDoc(id: string): boolean {
    const { memorySelection } = this.host.read();
    return memorySelection?.kind === 'doc' && memorySelection.id === id;
  }

  /** It stays to be read, with nothing left that would act on it. */
  private gone(): void {
    this.detail({ data: { ...this.held(), gone: true }, loading: false });
  }

  /** The first read failed. A document that is not there was removed since it was listed; the task that stands there still may be the one that is not there any more. */
  private failed(selection: Selection, error: ApiError): void {
    if (this.isAway()) return this.defer(selection);
    if (error.code === 'not_found' && selection.kind === 'doc') return this.gone();
    const { data } = this.host.read().memoryDetail;
    const isGone = error.code === 'not_found' && selection.kind === 'annotation' && data.task?.short_id === selection.taskRef;
    this.detail({ loading: false, error, ...(isGone ? { data: { ...data, gone: true } } : {}) });
  }

  private detail(patch: Partial<DashboardState['memoryDetail']>): void {
    this.host.set({ memoryDetail: { ...this.host.read().memoryDetail, ...patch } });
  }

  private client(): ApiClient {
    const client = this.host.client();
    if (client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return client;
  }
}
