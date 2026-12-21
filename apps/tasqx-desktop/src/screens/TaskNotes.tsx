import type { Annotation, TaskDetail } from '../api/types';
import { calendarDay } from '../state/due';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { useNow } from '../state/useNow';
import { Button } from '../ui/primitives';
import { AddField, PaneSection, useWrites } from './paneWrites';

/** The task's annotations, newest first, and the field that adds one (D329). */

/**
 * Newest first. The daemon answers one page counted back from the newest but
 * spells it oldest-first inside the page (D142, ordered by the UUIDv7 `id`),
 * and "Show older" appends the page below it — so the whole list is ordered by
 * that same id rather than by the page it arrived in.
 */
function newestFirst(annotations: Annotation[]): Annotation[] {
  return [...annotations].sort((a, b) => b.id.localeCompare(a.id));
}

function NoteWhen({ iso, now, said = '' }: { iso: string; now: number; said?: string }) {
  const at = Date.parse(iso);
  return (
    <span className="pane-when" title={relativeTime(iso, now).absolute}>
      {said}
      {Number.isNaN(at) ? iso : calendarDay(at, now)}
    </span>
  );
}

function NoteRow({ note, now }: { note: Annotation; now: number }) {
  return (
    <li className="pane-note" data-item>
      <NoteWhen iso={note.created} now={now} />
      {/* Plain text, always: an annotation body is never HTML. */}
      <p className="note-body">{note.body}</p>
    </li>
  );
}

export function TaskNotes({ task, busy }: { task: TaskDetail; busy: boolean }) {
  const { store } = useStore();
  const { writable } = useWrites();
  const now = useNow(60_000);
  if (task.annotations_total === 0 && task.annotations_removed.length === 0) return null;
  return (
    <PaneSection name="notes" label="Annotations" count={task.annotations_total}>
      <ul className="pane-list">
        {newestFirst(task.annotations).map((note) => (
          <NoteRow key={note.id} note={note} now={now} />
        ))}
        {task.annotations_removed.map((tombstone) => (
          <li className="pane-note" key={tombstone.id}>
            <NoteWhen iso={tombstone.removed} now={now} said="removed " />
          </li>
        ))}
      </ul>
      {task.annotations_next_offset !== null && (
        <Button size="sm" disabled={!writable} aria-busy={busy || undefined} onClick={() => void store.loadOlderAnnotations()}>
          Show older
        </Button>
      )}
    </PaneSection>
  );
}

/** At the pane's end; `a` reaches it from anywhere in the pane. */
export function NoteComposer({ task }: { task: number }) {
  const { store } = useStore();
  const { offers } = useWrites();
  if (!offers('annotation.add')) return null;
  return (
    <div className="pane-compose" data-focus-group="compose">
      <AddField
        task={task}
        kind="note"
        label={`Add an annotation to #${task}`}
        placeholder="Add an annotation…"
        paneKey="a"
        send={async (body) => void (await store.taskAction(task, 'annotation.add', { body }))}
      />
    </div>
  );
}
