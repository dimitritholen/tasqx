import { useRef, useState } from 'react';

import type { Annotation, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { useStore } from '../state/store';
import { taskRef } from '../state/taskRef';
import { NoteEditor } from './NoteEditor';
import { EDIT, MOVE, NoteWhen, seen } from './noteParts';
import { PaneAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, usePaneText } from './PaneField';
import { excerpt } from './paneNames';
import { ItemButton } from './paneParts';
import { useWrites } from './paneWrites';

/** One annotation: edited, moved to another task or removed where it stands (#112). */
export function NoteRow({ task, note, extra, now, ask }: { task: TaskDetail; note: Annotation; extra: string; now: number; ask: Ask }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const [edited] = usePaneText(task, EDIT + note.id);
  const [target] = usePaneText(task, MOVE + note.id);
  const [{ form, byHand }, setOpen] = useState<{ form: 'edit' | 'move' | null; byHand: boolean }>({
    form: edited !== '' ? 'edit' : target !== '' ? 'move' : null,
    byHand: false,
  });
  const mover = useRef<HTMLButtonElement>(null);
  const name = excerpt(note.body) + extra;
  const close = () => setOpen({ form: null, byHand: false });

  function closeMove(): void {
    close();
    mover.current?.focus();
  }

  return (
    <li className="pane-note" data-item>
      <div className="pane-item-head">
        <NoteWhen iso={note.created} now={now} />
        {form !== 'edit' && (
          <>
            {/* Saving a body the daemon cut short would cut the note short. */}
            {offers('annotation.update') && note.body_truncated !== true && (
              <ItemButton
                icon="edit"
                label={`Edit annotation: ${name}`}
                disabled={!writable}
                onClick={() => setOpen({ form: 'edit', byHand: true })}
              />
            )}
            {offers('annotation.move') && (
              <ItemButton
                icon="move"
                label={`Move annotation: ${name}`}
                buttonRef={mover}
                expanded={form === 'move'}
                disabled={!writable}
                onClick={() => (form === 'move' ? closeMove() : setOpen({ form: 'move', byHand: true }))}
              />
            )}
            {offers('annotation.remove') && (
              <ItemButton
                icon="trash"
                label={`Remove annotation: ${name}`}
                danger
                disabled={!writable}
                onClick={() => ask.ask(note.id, 'That annotation')}
              />
            )}
          </>
        )}
      </div>
      {/* Plain text, always: an annotation body is never HTML. */}
      {form === 'edit' ? (
        <NoteEditor task={task} note={note} name={name} focus={byHand} onClose={close} />
      ) : (
        <p className="note-body">{note.body}</p>
      )}
      {form !== 'edit' && edited !== '' && <p className="pane-hint">Your unsaved edit of this is kept; Edit opens it.</p>}
      {form === 'move' && (
        <AddField
          task={task}
          kind={MOVE + note.id}
          about={note.body}
          method="annotation.move"
          label="Move to task"
          placeholder="#12"
          verb="Move"
          autoFocus={byHand}
          onEscape={closeMove}
          send={async (text) => {
            const { to } = await store.task.write<{ to: { short_id: number; title: string } }>(task.id, 'annotation.move', {
              ref: task.id,
              annotation_id: note.id,
              to: taskRef(text),
            });
            ask.say(`Moved to #${to.short_id} ${to.title}.`);
          }}
        />
      )}
      {ask.key === note.id && (
        <PaneAsk
          ask={ask}
          label={`Remove annotation: ${name}`}
          subject={note.body}
          method="annotation.remove"
          verb="Remove annotation"
          done="Removed the annotation."
          send={async () => {
            const params = { ref: task.id, annotation_id: note.id };
            await store.task.write(task.id, 'annotation.remove', params, guardOn(task, seen(note.id)));
          }}
        >
          <p>Remove this annotation from #{task.short_id}? Its text is erased for good; undo does not bring it back.</p>
          <p className="pane-ask-quote">{note.body}</p>
        </PaneAsk>
      )}
    </li>
  );
}
