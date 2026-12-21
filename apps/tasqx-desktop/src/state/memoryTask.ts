import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { ANNOTATIONS_PAGE } from './openTask';
import type { DashboardState } from './store';

/** What the Memory inspector's task reads and changes of the store. */
export interface MemoryTaskHost {
  read: () => DashboardState;
  client: () => ApiClient | null;
  detail: (patch: Partial<DashboardState['memoryDetail']>) => void;
}

/** The Memory reader's `task.get`: one page of a task's annotations. The pane's reads are `OpenTask`'s. */
export function taskGet(client: ApiClient, ref: number | string, annotationsOffset?: number): Promise<TaskDetail> {
  return client.request<TaskDetail>('task.get', {
    ref,
    annotations_limit: ANNOTATIONS_PAGE,
    ...(annotationsOffset === undefined ? {} : { annotations_offset: annotationsOffset }),
  });
}

/**
 * The task an annotation open in Memory belongs to: its older notes, its
 * writes, and whether it is gone. Text typed for one that is gone has nothing
 * to go to, and is the reader's to copy or let go (D329).
 */
export class MemoryTask {
  constructor(private readonly host: MemoryTaskHost) {}

  /** Append the next page of the task's notes. */
  async loadOlder(): Promise<void> {
    const current = this.shown();
    const client = this.host.client();
    if (current === null || client === null || current.annotations_next_offset === null) return;
    this.host.detail({ loading: true, error: null });
    try {
      const next = await taskGet(client, current.short_id, current.annotations_next_offset);
      const merged = { ...next, annotations: [...current.annotations, ...next.annotations] };
      this.host.detail({ data: { ...this.host.read().memoryDetail.data, task: merged }, loading: false, error: null });
    } catch (err) {
      this.host.detail({ loading: false, error: toApiError(err) });
    }
  }

  /** `annotation.add`. It is saved once this resolves; the read after it goes on. Refused for a task that is gone, it says so. */
  async annotate(task: string, body: string): Promise<void> {
    try {
      await this.client().request('annotation.add', { ref: task, body });
    } catch (err) {
      this.goneIf(task, err);
      throw err;
    }
    void this.refresh(task);
  }

  /** `annotation.remove`; the task re-read shows the tombstone (D113) in its place. Refused as not there, the task may be gone: it is read to tell. */
  async removeAnnotation(task: string, annotationId: string): Promise<void> {
    try {
      await this.client().request('annotation.remove', { ref: task, annotation_id: annotationId });
    } catch (err) {
      if (toApiError(err).code === 'not_found') await this.refresh(task);
      throw err;
    }
    await this.refresh(task);
  }

  /** The task numbered `ref` could not be read. If it is the one shown and it is not there, it is gone. */
  failed(ref: number, err: unknown): void {
    const error = toApiError(err);
    const gone = error.code === 'not_found' && this.shown()?.short_id === ref;
    this.host.detail({ loading: false, error, ...(gone ? { data: { ...this.host.read().memoryDetail.data, gone: true } } : {}) });
  }

  /** After a write or an event, as many notes as are loaded. Nobody is told that the read failed, only that the task is gone. */
  async refresh(id = this.shown()?.id): Promise<void> {
    const client = this.host.client();
    if (client === null || id === undefined || this.shown()?.id !== id) return;
    try {
      const loaded = Math.max(ANNOTATIONS_PAGE, this.shown()!.annotations.length);
      const task = await client.request<TaskDetail>('task.get', { ref: id, annotations_limit: loaded });
      if (this.shown()?.id === id) this.host.detail({ data: { ...this.host.read().memoryDetail.data, task, gone: false }, loading: false, error: null });
    } catch (err) {
      this.goneIf(id, err);
    }
  }

  private goneIf(id: string, err: unknown): void {
    if (toApiError(err).code === 'not_found' && this.shown()?.id === id) this.host.detail({ data: { ...this.host.read().memoryDetail.data, gone: true } });
  }

  private shown(): TaskDetail | null {
    return this.host.read().memoryDetail.data.task;
  }

  private client(): ApiClient {
    const client = this.host.client();
    if (client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return client;
  }
}
