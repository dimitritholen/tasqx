import type { Annotation, TaskDetail } from '../api/types';

/** The oldest annotation of a page; the daemon pages by the UUIDv7 `id` (D142). */
export function oldest(annotations: Annotation[]): string | undefined {
  return annotations.reduce<string | undefined>((min, { id }) => (min === undefined || id < min ? id : min), undefined);
}

/** Known to be off this task, removed or moved. One that is only not loaded yet is neither. */
export function noteGone(task: TaskDetail, note: string): boolean {
  if (task.annotations.some(({ id }) => id === note)) return false;
  if (task.annotations_next_offset === null || task.annotations_removed.some(({ id }) => id === note)) return true;
  const reach = oldest(task.annotations);
  return reach !== undefined && reach < note;
}
