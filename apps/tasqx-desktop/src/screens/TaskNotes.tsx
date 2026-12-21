import { useRef, useState } from 'react';

import type { Annotation, TaskDetail } from '../api/types';
import { calendarDay } from '../state/due';
import { guardOn, noteGone, paneKey } from '../state/openTask';
import type { PaneText } from '../state/openTask';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { taskRef } from '../state/taskRef';
import { useNow } from '../state/useNow';
import { Button } from '../ui/primitives';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, LeftText, PaneInput, typedFor, useFieldFocus, usePaneText } from './PaneField';
import { excerpt, inlineKeys, ItemButton, NotTaken, PaneSection, Refusal, tellApart, useWrite, useWrites } from './paneWrites';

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

const EDIT = 'edit-note:';
const MOVE = 'move-note:';

/** What the reader sees of an annotation: changing or erasing it is decided on this. */
const seen = (id: string) => (task: TaskDetail) => task.annotations.find((note) => note.id === id)?.body;

function NoteWhen({ iso, now, said = '' }: { iso: string; now: number; said?: string }) {
  const at = Date.parse(iso);
  return (
    <span className="pane-when" title={relativeTime(iso, now).absolute}>
      {said}
      {Number.isNaN(at) ? iso : calendarDay(at, now)}
    </span>
  );
}

/**
 * Editing in place. The text lives in the store with the body it started from,
 * so a note changed elsewhere meanwhile is shown beside it instead of written
 * over. Esc puts the form away and keeps the text; only Discard drops it.
 */
function NoteEditor({
  task,
  note,
  name,
  focus,
  onClose,
}: {
  task: TaskDetail;
  note: Annotation;
  name: string;
  focus: boolean;
  onClose: () => void;
}) {
  const { state, store } = useStore();
  const { can } = useWrites();
  const enabled = can('annotation.update');
  const kind = EDIT + note.id;
  const { busy, error, run } = useWrite(task.id, kind);
  const field = useFieldFocus(focus);
  const { text = note.body, base = note.body } = state.paneText[paneKey(task.id, kind)] ?? {};
  // Nothing typed yet: the field follows the note.
  const untouched = text === base;
  const shown = untouched ? note.body : text;
  const changed = note.body !== base && note.body !== shown;

  function type(value: string): void {
    const from = untouched ? note.body : base;
    const name = { id: task.id, shortId: task.short_id, title: task.title };
    store.task.setText(task.id, kind, value === from ? null : { task: name, kind, text: value, base: from, about: from });
  }

  function discard(): void {
    store.task.setText(task.id, kind, null);
    onClose();
  }

  /** Over the body now shown, and no other: the reader has seen that one. */
  async function save(): Promise<void> {
    if (!enabled) return;
    if (shown === note.body) return discard();
    await run(async () => {
      await store.task.write(
        task.id,
        'annotation.update',
        { ref: task.id, annotation_id: note.id, body: shown },
        guardOn(task, seen(note.id)),
      );
      if (store.task.sent(task.id, kind, shown)) onClose();
    });
  }

  return (
    <form
      className="pane-edit"
      aria-label={`Edit annotation: ${name}`}
      onKeyDown={inlineKeys(onClose)}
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
          <p>It was changed elsewhere while you were editing. Nothing of yours was saved. It now says:</p>
          <p className="pane-ask-quote">{note.body}</p>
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

function NoteRow({ task, note, extra, now, ask }: { task: TaskDetail; note: Annotation; extra: string; now: number; ask: Ask }) {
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

/** Text typed over, or about, an annotation that is no longer on this task. */
function LeftNote({ task, left }: { task: TaskDetail; left: PaneText }) {
  const { store } = useStore();
  const { offers, can } = useWrites();
  const { busy, error, run } = useWrite(task.id, `re-add:${left.kind}`);
  const drop = () => store.task.setText(task.id, left.kind, null);
  const about = excerpt(left.about ?? '');
  if (left.kind.startsWith(MOVE)) {
    return <LeftText said={`This was where to move an annotation that is gone: “${about}”.`} text={left.text} onDiscard={drop} />;
  }
  const removed = task.annotations_removed.some(({ id }) => EDIT + id === left.kind);
  return (
    <>
      <LeftText
        said={`The annotation you were editing was ${removed ? 'removed' : 'moved or removed'} elsewhere.`}
        text={left.text}
        onDiscard={drop}
      >
        {offers('annotation.add') && (
          <Button
            size="sm"
            disabled={!can('annotation.add')}
            aria-busy={busy || undefined}
            onClick={() =>
              void run(async () => {
                await store.task.write(task.id, 'annotation.add', { ref: task.id, body: left.text });
                drop();
              })
            }
          >
            Add as a new annotation
          </Button>
        )}
      </LeftText>
      <Refusal error={error} />
    </>
  );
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
  const some = task.annotations_total > 0 || task.annotations_removed.length > 0 || left.length > 0;
  // Once shown it stays: moving the last one away is said in this section.
  const [shown, setShown] = useState(some);
  if (some && !shown) setShown(true);
  if (!some && !shown) return null;
  const notes = newestFirst(task.annotations);
  const extras = tellApart(notes.map(({ body, created }) => ({ body, detail: relativeTime(created, now).absolute })));
  return (
    <PaneSection name="notes" label="Annotations" count={task.annotations_total} said={ask.said}>
      {left.map((each) => (
        <LeftNote key={each.kind} task={task} left={each} />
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
        paneKey="a"
        send={async (body) => void (await store.task.write(task.id, 'annotation.add', { ref: task.id, body }))}
      />
    </div>
  );
}
