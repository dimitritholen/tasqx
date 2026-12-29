import type { ApiClient } from '../api/client';
import type { Annotation, TaskDetail } from '../api/types';

/**
 * How many annotations one `task.get` brings back. Without a limit the daemon
 * returns the whole history in one page (D63) and `annotations_next_offset` is
 * always null, so "Show older" would have nothing to show.
 */
export const ANNOTATIONS_PAGE = 20;

/** The oldest annotation of a page; the daemon pages by the UUIDv7 `id` (D142). */
export function oldest(annotations: Annotation[]): string | undefined {
  return annotations.reduce<string | undefined>((min, { id }) => (min === undefined || id < min ? id : min), undefined);
}

/**
 * The one `task.get` the pane makes. It reaches back at least as far as the
 * annotations already loaded: a refresh must not fold away the older ones
 * someone is reading, and a new one must not push the last of them out.
 */
export async function getTask(client: ApiClient, ref: number | string, loaded: Annotation[], limit = 0): Promise<TaskDetail> {
  const reach = oldest(loaded);
  for (let size = Math.max(ANNOTATIONS_PAGE, loaded.length, limit); ; size += ANNOTATIONS_PAGE) {
    const task = await client.request<TaskDetail>('task.get', { ref, annotations_limit: size });
    const least = oldest(task.annotations);
    if (task.annotations_next_offset === null || reach === undefined || least === undefined || least <= reach) return task;
  }
}

/** Known to be off this task, removed or moved. One that is only not loaded yet is neither. */
export function noteGone(task: TaskDetail, note: string): boolean {
  if (task.annotations.some(({ id }) => id === note)) return false;
  if (task.annotations_next_offset === null || task.annotations_removed.some(({ id }) => id === note)) return true;
  const reach = oldest(task.annotations);
  return reach !== undefined && reach < note;
}
