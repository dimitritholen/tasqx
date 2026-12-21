import type { Annotation, TaskDetail } from '../api/types';
import { noteGone } from '../state/annotations';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { useNow } from '../state/useNow';
import { Button } from '../ui/primitives';
import { LeftNote } from './LeftNote';
import { leftName, typedFor } from './LeftText';
import { EDIT } from './NoteEditor';
import { MOVE, NoteRow, NoteWhen } from './NoteRow';
import { useAsk } from './PaneAsk';
import { AddField, usePaneText } from './PaneField';
import { apart, tellApart } from './paneNames';
import { PaneSection } from './paneParts';
import { useWrites } from './paneWrites';

/**
 * The task's annotations, newest first: each edited, moved to another task or
 * removed where it stands (#112), and the field that adds one (D329).
 */

/**
 * Newest first. The daemon answers one page counted back from the newest but
 * spells it oldest-first inside the page (D142, ordered by the UUIDv7 `id`),
 * so the list is ordered by that same id.
 */
function newestFirst(annotations: Annotation[]): Annotation[] {
  return [...annotations].sort((a, b) => b.id.localeCompare(a.id));
}

export function TaskNotes({ task, busy }: { task: TaskDetail; busy: boolean }) {
  const { state, store } = useStore();
  const { writable } = useWrites();
  const now = useNow(60_000);
  const ask = useAsk(task.id, 'note', (id) => noteGone(task, id));
  const left = typedFor(
    state.paneText,
    ({ task: { id }, kind }) =>
      id === task.id && (kind.startsWith(EDIT) || kind.startsWith(MOVE)) && noteGone(task, kind.slice(kind.indexOf(':') + 1)),
  );
  const leftNames = apart(left.map((each) => ({ name: leftName(each), id: each.kind.slice(-8) })));
  const some = task.annotations_total > 0 || task.annotations_removed.length > 0 || left.length > 0;
  // Without the last one it still has to say where that went.
  if (!some && ask.key === null && ask.said === null) return null;
  const notes = newestFirst(task.annotations);
  const extras = tellApart(notes.map(({ id, body, created }) => ({ id, body, detail: relativeTime(created, now).absolute })));
  return (
    <PaneSection name="notes" label="Annotations" count={task.annotations_total} said={ask.said}>
      {left.map((each, at) => (
        <LeftNote key={each.kind} task={task} left={each} name={leftNames[at]!} />
      ))}
      <ul className="pane-list">
        {notes.map((note, at) => (
          <NoteRow key={note.id} task={task} note={note} extra={extras[at]!} now={now} ask={ask} />
        ))}
        {task.annotations_removed.map((tombstone) => (
          <li className="pane-note" key={tombstone.id}>
            <NoteWhen iso={tombstone.removed} now={now} said="removed " />
          </li>
        ))}
      </ul>
      {task.annotations_next_offset !== null && (
        <Button size="sm" disabled={!writable} aria-busy={busy || undefined} onClick={() => void store.task.loadOlder()}>
          Show older
        </Button>
      )}
    </PaneSection>
  );
}

/** At the pane's end; `a` reaches it from anywhere in the pane. */
export function NoteComposer({ task }: { task: TaskDetail }) {
  const { store } = useStore();
  const { offers } = useWrites();
  const [typed] = usePaneText(task, 'note');
  if (!offers('annotation.add') && typed === '') return null;
  return (
    <div className="pane-compose" data-focus-group="compose">
      <AddField
        task={task}
        kind="note"
        method="annotation.add"
        label={`Add an annotation to #${task.short_id}`}
        placeholder="Add an annotation…"
        shortcut="a"
        send={async (body) => void (await store.task.write(task.id, 'annotation.add', { ref: task.id, body }))}
      />
    </div>
  );
}
