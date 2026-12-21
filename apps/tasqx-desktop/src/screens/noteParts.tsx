import type { TaskDetail } from '../api/types';
import { calendarDay } from '../state/due';
import { relativeTime } from '../state/relative';

/** The fields an annotation has in the store, before its id. */
export const EDIT = 'edit-note:';
export const MOVE = 'move-note:';

/** What the reader sees of an annotation: changing or erasing it is decided on this. */
export const seen = (id: string) => (task: TaskDetail) => task.annotations.find((note) => note.id === id)?.body;

export function NoteWhen({ iso, now, said = '' }: { iso: string; now: number; said?: string }) {
  const at = Date.parse(iso);
  return (
    <span className="pane-when" title={relativeTime(iso, now).absolute}>
      {said}
      {Number.isNaN(at) ? iso : calendarDay(at, now)}
    </span>
  );
}
