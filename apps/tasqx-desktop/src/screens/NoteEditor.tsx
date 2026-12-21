import type { Annotation, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { movedOn, paneKey } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { PaneInput } from './PaneField';
import { inlineKeys, useFieldFocus } from './paneFocus';
import { NotTaken, outcome, Refusal } from './paneParts';
import { useUnanswered, useWrite, useWrites } from './paneWrites';
import { Quote } from './Quote';

/** The field an edit of an annotation has in the store, before its id. */
export const EDIT = 'edit-note:';

/** What the reader sees of an annotation: changing or erasing it is decided on this. */
export const noteSeen = (id: string) => (task: TaskDetail) => task.annotations.find((note) => note.id === id)?.body;

export interface NoteEditorProps {
  task: TaskDetail;
  note: Annotation;
  name: string;
  focus: boolean;
  onClose: () => void;
}

/** What is typed over the note, what it stands on, and the one write that saves it. */
function useNoteEdit({ task, note, onClose }: NoteEditorProps) {
  const { state, store } = useStore();
  const { can } = useWrites();
  const enabled = can('annotation.update');
  const kind = EDIT + note.id;
  const { busy, error, run } = useWrite(task.id, kind);
  const unanswered = useUnanswered(task.id);
  // Nothing typed yet: the field follows the note.
  const { text: shown = note.body, base = note.body, saved } = state.paneText[paneKey(task.id, kind)] ?? {};
  // While our own save is out, a new body may well be that one.
  const changed = !busy && note.body !== shown && movedOn({ base, saved }, note.body);

  function type(value: string): void {
    const name = { id: task.id, shortId: task.short_id, title: task.title };
    store.fields.setText(task.id, kind, { task: name, kind, text: value, base, saved, about: base });
  }

  function discard(): void {
    store.fields.discard(task.id, kind);
    onClose();
  }

  /** Over the body now shown, and no other: the reader has seen that one. */
  async function save(): Promise<void> {
    if (!enabled || busy) return;
    if (!store.fields.has(task.id, kind)) return onClose();
    const params = { ref: task.id, annotation_id: note.id, body: shown };
    const sent = await run(async () => {
      await store.task.write(task.id, 'annotation.update', params, guardOn(task, noteSeen(note.id)));
      return noteSeen(note.id)(store.task.newest(task.id) ?? task);
    });
    if (sent && !store.fields.has(task.id, kind)) onClose();
  }
  return { enabled, busy, error, unanswered, shown, changed, type, discard, save };
}

/**
 * Editing in place. The text lives in the store with the body it started from,
 * so a note changed elsewhere meanwhile is shown beside it instead of written
 * over. Esc puts the form away and keeps the text; only Discard drops it.
 */
export function NoteEditor(props: NoteEditorProps) {
  const { enabled, busy, error, unanswered, shown, changed, type, discard, save } = useNoteEdit(props);
  const field = useFieldFocus(props.focus);
  return (
    <form
      className="pane-edit"
      aria-label={`Edit annotation: ${props.name}`}
      onKeyDown={inlineKeys(props.onClose)}
      onSubmit={(event) => {
        event.preventDefault();
        if (!changed) void save();
      }}
    >
      <PaneInput
        field={field}
        label="Annotation"
        value={shown}
        enabled={enabled}
        block
        onChange={type}
        onSend={() => void (changed || save())}
      />
      <NotTaken method="annotation.update" />
      {changed && (
        <div className="edit-notice" role="alert">
          <p>It was changed elsewhere while you were editing. {outcome(unanswered)} It now says:</p>
          <Quote text={props.note.body} />
        </div>
      )}
      <Refusal error={changed && error?.code === 'conflict' ? null : error} />
      <div className="edit-buttons">
        <Button
          size="sm"
          variant="primary"
          type={changed ? 'button' : 'submit'}
          disabled={!enabled}
          aria-busy={busy || undefined}
          onClick={changed ? () => void save() : undefined}
        >
          {changed ? 'Save mine over it' : 'Save'}
        </Button>
        <Button size="sm" variant="ghost" onClick={discard}>
          {changed ? 'Use theirs' : 'Discard'}
        </Button>
      </div>
    </form>
  );
}
