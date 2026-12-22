import { useRef, useState } from 'react';
import type { RefObject } from 'react';

import type { Annotation, TaskDetail } from '../api/types';
import { calendarDay } from '../state/due';
import { guardOn } from '../state/openTask';
import type { Match } from '../state/paneFields';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { EDIT, NoteEditor, noteSeen } from './NoteEditor';
import { PaneAsk } from './PaneAsk';
import type { Ask, Still } from './PaneAsk';
import { usePaneText } from './PaneField';
import { excerpt } from './paneNames';
import { ItemButton } from './paneParts';
import { useWrites } from './paneWrites';
import { Quote } from './Quote';
import { TargetForm } from './TargetForm';

/** One annotation: edited, moved to another task or removed where it stands (#112). */

/** The field a move of an annotation has in the store, before its id. */
export const MOVE = 'move-note:';

export function NoteWhen({ iso, now, said = '' }: { iso: string; now: number; said?: string }) {
  const at = Date.parse(iso);
  return (
    <span className="pane-when" title={relativeTime(iso, now).absolute}>
      {said}
      {Number.isNaN(at) ? iso : calendarDay(at, now)}
    </span>
  );
}

interface NoteProps {
  task: TaskDetail;
  note: Annotation;
  /** What its controls are named by. */
  name: string;
  ask: Ask;
}

interface NoteActionsProps extends NoteProps {
  mover: RefObject<HTMLButtonElement | null>;
  moving: boolean;
  onEdit: () => void;
  onMove: () => void;
}

function NoteActions({ note, name, ask, mover, moving, onEdit, onMove }: NoteActionsProps) {
  const { offers, writable } = useWrites();
  return (
    <span className="item-acts">
      {/* Saving a body the daemon cut short would cut the note short. */}
      {offers('annotation.update') && note.body_truncated !== true && (
        <ItemButton icon="edit" label={`Edit annotation: ${name}`} disabled={!writable} onClick={onEdit} />
      )}
      {offers('annotation.move') && (
        <ItemButton icon="move" label={`Move annotation: ${name}`} buttonRef={mover} expanded={moving} disabled={!writable} onClick={onMove} />
      )}
      {offers('annotation.remove') && (
        <ItemButton
          icon="trash"
          label={`Remove annotation: ${name}`}
          danger
          disabled={!writable}
          onClick={(event) => ask.ask(note.id, 'That annotation', event)}
        />
      )}
    </span>
  );
}

interface MoveNoteProps extends NoteProps {
  focus: boolean;
  onClose: () => void;
}

function MoveNote({ task, note, name, ask, focus, onClose }: MoveNoteProps) {
  const { store } = useStore();
  async function send({ node }: Match): Promise<void> {
    const params = { ref: task.id, annotation_id: note.id, to: node.replace(/^task:/, '') };
    const { to } = await store.task.write<{ to: { short_id: number; title: string } }>(task.id, 'annotation.move', params);
    ask.say(`Moved to #${to.short_id} ${to.title}.`);
  }
  return (
    <TargetForm
      task={task}
      kind={MOVE + note.id}
      about={note.body}
      name={`Move annotation: ${name}`}
      method="annotation.move"
      label="Move to task"
      placeholder="#12, or words from its title"
      verb="Move"
      doing="move it there"
      autoFocus={focus}
      onEscape={onClose}
      send={send}
    />
  );
}

function RemoveNote({ task, note, name, ask }: NoteProps) {
  const { store } = useStore();
  async function send(still: Still): Promise<void> {
    const params = { ref: task.id, annotation_id: note.id };
    await store.task.write(task.id, 'annotation.remove', params, guardOn(task, noteSeen(note.id), still));
  }
  return (
    <PaneAsk
      ask={ask}
      label={`Remove annotation: ${name}`}
      subject={note.body}
      method="annotation.remove"
      verb="Remove annotation"
      done="Removed the annotation."
      send={send}
    >
      <p>Remove this annotation from #{task.short_id}? Its text is erased for good; undo does not bring it back.</p>
      <Quote text={note.body} />
    </PaneAsk>
  );
}

export interface NoteRowProps {
  task: TaskDetail;
  note: Annotation;
  extra: string;
  now: number;
  ask: Ask;
}

export function NoteRow({ task, note, extra, now, ask }: NoteRowProps) {
  const [edited] = usePaneText(task, EDIT + note.id);
  const [target] = usePaneText(task, MOVE + note.id);
  // A form with something in it is found open again.
  const found = edited !== '' ? 'edit' : target !== '' ? 'move' : null;
  const [{ form, byHand }, setOpen] = useState<{ form: 'edit' | 'move' | null; byHand: boolean }>({ form: found, byHand: false });
  const mover = useRef<HTMLButtonElement>(null);
  const shared = { task, note, name: excerpt(note.body) + extra, ask };
  const close = () => setOpen({ form: null, byHand: false });
  const closeMove = () => {
    close();
    mover.current?.focus();
  };
  return (
    <li className="pane-note" data-item>
      <div className="pane-item-head">
        <NoteWhen iso={note.created} now={now} />
        {form !== 'edit' && (
          <NoteActions
            {...shared}
            mover={mover}
            moving={form === 'move'}
            onEdit={() => setOpen({ form: 'edit', byHand: true })}
            onMove={() => (form === 'move' ? closeMove() : setOpen({ form: 'move', byHand: true }))}
          />
        )}
      </div>
      {/* Plain text, always: an annotation body is never HTML. */}
      {form === 'edit' ? (
        <NoteEditor task={task} note={note} name={shared.name} focus={byHand} onClose={close} />
      ) : (
        <p className="note-body">{note.body}</p>
      )}
      {form !== 'edit' && edited !== '' && <p className="pane-hint">Your unsaved edit of this is kept; Edit opens it.</p>}
      {form === 'move' && <MoveNote {...shared} focus={byHand} onClose={closeMove} />}
      {ask.key === note.id && <RemoveNote {...shared} />}
    </li>
  );
}
