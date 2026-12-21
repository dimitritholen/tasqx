import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';

import type { Annotation, TaskDetail } from '../api/types';
import { calendarDay } from '../state/due';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { useNow } from '../state/useNow';
import { Button } from '../ui/primitives';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, ItemButton, PaneSection, Refusal, usePaneText, useWrite, useWrites } from './paneWrites';
import { taskRef } from './TaskLinks';

/**
 * The task's annotations, newest first: each edited, moved to another task or
 * removed where it stands (#112), and the field that adds one (D329).
 */

/**
 * Newest first. The daemon answers one page counted back from the newest but
 * spells it oldest-first inside the page (D142, ordered by the UUIDv7 `id`),
 * and "Show older" appends the page below it — so the whole list is ordered by
 * that same id rather than by the page it arrived in.
 */
function newestFirst(annotations: Annotation[]): Annotation[] {
  return [...annotations].sort((a, b) => b.id.localeCompare(a.id));
}

const EXCERPT = 40;

/** Enough of a text to tell its control from the next one's. */
export function excerpt(body: string): string {
  const line = body.trim().split('\n', 1)[0]!;
  return line.length > EXCERPT ? `${line.slice(0, EXCERPT).trimEnd()}…` : line;
}

const editKey = (task: number, note: string) => `${task}:edit-note:${note}`;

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
 * over, and nothing typed goes unless the reader lets it go.
 */
function NoteEditor({ task, note, focus }: { task: TaskDetail; note: Annotation; focus: boolean }) {
  const { state, store } = useStore();
  const { writable } = useWrites();
  const { busy, error, run } = useWrite();
  const field = useRef<HTMLTextAreaElement>(null);
  const key = editKey(task.short_id, note.id);
  const { text = note.body, base = note.body } = state.paneText[key] ?? {};
  // Nothing typed yet: the field follows the note.
  const untouched = text === base;
  const shown = untouched ? note.body : text;
  const changed = note.body !== base && note.body !== shown;
  const close = () => store.setPaneText(key, null);

  useEffect(() => {
    if (!focus || field.current === null) return;
    field.current.focus();
    field.current.setSelectionRange(field.current.value.length, field.current.value.length);
  }, [focus]);

  /** `over` is the body the reader last saw: only that one is written over. */
  async function save(over: string): Promise<void> {
    if (!writable) return;
    if (shown === note.body) return close();
    const same = (now: TaskDetail) => now.annotations.some((other) => other.id === note.id && other.body === over);
    const sent = await run(async () => {
      await store.guardedAction(task, 'annotation.update', { annotation_id: note.id, body: shown }, same);
    });
    if (sent && store.getState().paneText[key]?.text === shown) close();
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !changed) {
      event.preventDefault();
      event.stopPropagation();
      void save(note.body);
    } else if (event.key === 'Escape' && shown === note.body) {
      // Nothing was typed, so there is nothing to leave behind: it closes.
      event.stopPropagation();
      close();
    }
  }

  return (
    <form
      className="pane-edit"
      aria-label={`Edit annotation: ${excerpt(note.body)}`}
      onSubmit={(event) => {
        event.preventDefault();
        if (!changed) void save(note.body);
      }}
    >
      <div className="pane-field" data-off={writable ? undefined : 'true'}>
        <textarea
          ref={field}
          aria-label="Annotation"
          rows={3}
          value={shown}
          readOnly={!writable}
          onChange={(event) => store.setPaneText(key, { text: event.target.value, base: untouched ? note.body : base })}
          onKeyDown={onKeyDown}
        />
      </div>
      {changed && (
        <div className="edit-notice" role="alert">
          <p>It was changed elsewhere while you were editing. Nothing of yours was saved. It now says:</p>
          <p className="pane-ask-quote">{note.body}</p>
        </div>
      )}
      <Refusal error={error} />
      <div className="edit-buttons">
        {changed ? (
          <Button size="sm" variant="primary" disabled={!writable} aria-busy={busy || undefined} onClick={() => void save(note.body)}>
            Save mine over it
          </Button>
        ) : (
          <Button size="sm" variant="primary" type="submit" disabled={!writable} aria-busy={busy || undefined}>
            Save
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={close}>
          {changed ? 'Use theirs' : 'Discard'}
        </Button>
      </div>
    </form>
  );
}

function NoteRow({ task, note, now, ask }: { task: TaskDetail; note: Annotation; now: number; ask: Ask }) {
  const id = task.short_id;
  const { state, store } = useStore();
  const { offers, writable } = useWrites();
  const [target, setTarget] = usePaneText(`${id}:move-note:${note.id}`);
  const [opened, setOpened] = useState<'edit' | 'move' | null>(null);
  const mover = useRef<HTMLButtonElement>(null);
  const editing = state.paneText[editKey(id, note.id)] !== undefined;
  const moving = !editing && (opened === 'move' || target !== '');
  const name = excerpt(note.body);

  function closeMove(): void {
    setTarget(null);
    setOpened(null);
    mover.current?.focus();
  }

  return (
    <li className="pane-note" data-item>
      <div className="pane-item-head">
        <NoteWhen iso={note.created} now={now} />
        {!editing && (
          <>
            {/* Saving a body the daemon cut short would cut the note short. */}
            {offers('annotation.update') && note.body_truncated !== true && (
              <ItemButton
                icon="edit"
                label={`Edit annotation: ${name}`}
                disabled={!writable}
                onClick={() => {
                  setOpened('edit');
                  store.setPaneText(editKey(id, note.id), { text: note.body, base: note.body });
                }}
              />
            )}
            {offers('annotation.move') && (
              <ItemButton
                icon="move"
                label={`Move annotation: ${name}`}
                buttonRef={mover}
                expanded={moving}
                disabled={!writable}
                onClick={() => (moving ? closeMove() : setOpened('move'))}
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
      {editing ? <NoteEditor task={task} note={note} focus={opened === 'edit'} /> : <p className="note-body">{note.body}</p>}
      {moving && (
        <AddField
          task={id}
          kind={`move-note:${note.id}`}
          label="Move to task"
          placeholder="#12"
          verb="Move"
          autoFocus={opened === 'move'}
          onEscape={closeMove}
          send={async (text) => {
            const { to } = await store.taskAction<{ to: { short_id: number; title: string } }>(id, 'annotation.move', {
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
          verb="Remove annotation"
          done="Removed the annotation."
          send={async () => void (await store.taskAction(id, 'annotation.remove', { annotation_id: note.id }))}
        >
          <p>Remove this annotation from #{id}? Its text is erased for good; undo does not bring it back.</p>
          <p className="pane-ask-quote">{note.body}</p>
        </PaneAsk>
      )}
    </li>
  );
}

/** Text typed over a note that is no longer in the list: nothing to save it to, and still the reader's. */
function OrphanEdit({ task, note, text }: { task: TaskDetail; note: string; text: string }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { busy, error, run } = useWrite();
  const drop = () => store.setPaneText(editKey(task.short_id, note), null);
  const removed = task.annotations_removed.some((tombstone) => tombstone.id === note);
  const older = !removed && task.annotations_next_offset !== null;
  return (
    <div className="edit-notice" role="group" aria-label="Unsaved annotation" data-item>
      <p>
        {older
          ? 'The annotation you were editing is further down; Show older brings it back. You typed:'
          : `The annotation you were editing was ${removed ? 'removed' : 'moved or removed'} elsewhere. You typed:`}
      </p>
      <p className="pane-ask-quote">{text}</p>
      <Refusal error={error} />
      <div className="edit-buttons">
        {!older && offers('annotation.add') && (
          <Button
            size="sm"
            disabled={!writable}
            aria-busy={busy || undefined}
            onClick={() =>
              void run(async () => {
                await store.taskAction(task.short_id, 'annotation.add', { body: text });
                drop();
              })
            }
          >
            Add as a new annotation
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={drop}>
          Discard
        </Button>
      </div>
    </div>
  );
}

export function TaskNotes({ task, busy }: { task: TaskDetail; busy: boolean }) {
  const { state, store } = useStore();
  const { writable } = useWrites();
  const now = useNow(60_000);
  const ask = useAsk((id) => task.annotations.some((note) => note.id === id));
  const prefix = editKey(task.short_id, '');
  const orphans = Object.entries(state.paneText)
    .filter(([key, { text, base }]) => key.startsWith(prefix) && text !== base)
    .map(([key, { text }]) => ({ note: key.slice(prefix.length), text }))
    .filter(({ note }) => !task.annotations.some((other) => other.id === note));
  const some = task.annotations_total > 0 || task.annotations_removed.length > 0 || orphans.length > 0;
  // Once shown it stays: moving the last one away is said in this section.
  const [shown, setShown] = useState(some);
  if (some && !shown) setShown(true);
  if (!some && !shown) return null;
  return (
    <PaneSection name="notes" label="Annotations" count={task.annotations_total} said={ask.said}>
      {orphans.map(({ note, text }) => (
        <OrphanEdit key={note} task={task} note={note} text={text} />
      ))}
      <ul className="pane-list">
        {newestFirst(task.annotations).map((note) => (
          <NoteRow key={note.id} task={task} note={note} now={now} ask={ask} />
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
