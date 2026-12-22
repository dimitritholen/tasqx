import type { FormEvent } from 'react';

import { useConnection } from '../api';
import type { TaskDetail } from '../api/types';
import { formatDuration, relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { Button, EmptyState, ErrorState, Field, Pill, Skeleton } from '../ui/primitives';
import { openTask } from '../shell/pane';
import { paneKey } from '../state/paneFields';
import { BackLinks } from './BackLinks';
import { DocInspector } from './DocInspector';
import { NotReadYet } from './NotReadYet';
import { leftName, LeftText } from './LeftText';
import { usePaneText } from './PaneField';
import { excerpt } from './paneNames';
import { Refusal, Unanswered } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { RemoveConfirm } from './RemoveConfirm';
import { useRemoval } from './useRemoval';
import { WriteButton } from './WriteButton';
import { useListFocus } from '../ui/useListFocus';

/**
 * The Memory Explorer's inspector: a whole doc (`memory.get`) or an
 * annotation's owning task (`task.get`), plus its explicit backlinks
 * (`link.list`, best-effort) and what can be done with it: a doc is edited,
 * refreshed and removed, a task gets a note and loses one. A body is always
 * plain `pre-wrap` text: Markdown from `memory.import` or another session is
 * untrusted, never rendered as HTML.
 */

/** The same text and the same write as the field in the task's own pane (D329). */
function AddNoteForm({ task, label, onAdded }: { task: TaskDetail; label: string; onAdded: () => void }) {
  const { store } = useStore();
  const [body, setBody] = usePaneText(task, 'note');
  const { busy, error, run } = useWrite(task.id, 'note');

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    const text = body.trim();
    if (text !== '' && (await run(() => store.openMemory.annotate(task.id, text)))) onAdded();
  }

  return (
    <form className="memory-note-form" onSubmit={(event) => void onSubmit(event)}>
      <Field label={label}>
        <textarea rows={3} value={body} onChange={(event) => setBody(event.target.value)} />
      </Field>
      <WriteButton size="sm" type="submit" loading={busy} disabled={body.trim() === ''}>
        Add
      </WriteButton>
      <Refusal error={error} />
    </form>
  );
}

/** A task that is gone takes no more notes: what was typed for it is the reader's to copy or let go (D329). */
function GoneTask({ task }: { task: TaskDetail }) {
  const { state, store } = useStore();
  const typed = state.paneText[paneKey(task.id, 'note')];
  const name = `#${task.short_id} “${excerpt(task.title)}”`;
  if (typed === undefined) return <p className="muted">{`${name} is gone: nothing can be added to it.`}</p>;
  const what = `${leftName(typed)} for ${name}`;
  return <LeftText name={what} said={`This was ${what}, which is gone.`} text={typed.text} onDiscard={() => store.fields.setText(task.id, 'note', null)} />;
}

/** The selected annotation is not on the task shown any more. That task stays, with what is typed for it, until the reader goes along. */
function Moved({ annotation, to }: { annotation: string; to: { shortId: number; title: string } }) {
  const { store } = useStore();
  return (
    <div className="memory-moved" role="status">
      <p>{`This annotation was moved to #${to.shortId} “${excerpt(to.title)}”.`}</p>
      <Button size="sm" onClick={() => void store.selectMemoryAnnotation(annotation, to.shortId)}>
        {`Show it on #${to.shortId}`}
      </Button>
    </div>
  );
}

function AnnotationInspector({ onChanged }: { onChanged: () => void }) {
  const { state, store } = useStore();
  const { removing, refused, remove } = useRemoval(onChanged);
  const { writable: live } = useWrites();
  const { list, ...focus } = useListFocus<HTMLDivElement>();
  const { task, links, gone, movedTo } = state.memoryDetail.data;
  const selection = state.memorySelection;
  if (task === null || selection?.kind !== 'annotation') return null;
  const moved = movedTo ?? null;

  return (
    <div className="inspector-panel" ref={list} tabIndex={-1} {...focus}>
      <header className="inspector-header">
        <h2 className="inspector-title">{task.title}</h2>
        <div className="inspector-badges">
          <span className="mono">#{task.short_id}</span>
          {task.project !== null && <Pill status="pending">{task.project}</Pill>}
        </div>
      </header>

      {moved !== null && <Moved annotation={selection.id} to={moved} />}

      <Button size="sm" onClick={() => openTask(task.short_id)}>
        Open in Tasks
      </Button>

      <section className="inspector-section" aria-labelledby="memory-notes">
        <h3 id="memory-notes">Annotations ({task.annotations_total})</h3>
        <ul className="note-list">
          {task.annotations.map((note) => (
            <li className={`note${note.id === selection.id ? ' note-open' : ''}`} key={note.id}>
              <span className="mono muted" title={relativeTime(note.created).absolute}>
                {relativeTime(note.created).relative}
              </span>
              <p className="note-body">{note.body}</p>
              {gone !== true && (
                <RemoveConfirm label="Remove" busy={removing === note.id} onConfirm={() => void remove(note.id, () => store.openMemory.removeAnnotation(task.id, note.id))} />
              )}
            </li>
          ))}
        </ul>
        {task.annotations_next_offset !== null && (
          <Button size="sm" disabled={!live} onClick={() => void store.openMemory.loadOlder()}>
            Show older
          </Button>
        )}
      </section>

      <Refusal error={refused} />
      <Unanswered task={task.id} />
      {gone === true ? <GoneTask task={task} /> : <AddNoteForm key={task.id} task={task} label={moved === null ? 'Add a note' : `Add a note to #${task.short_id}`} onAdded={onChanged} />}

      <BackLinks links={links} />

      <dl className="inspector-fields">
        <dt className="field-label">Estimate</dt>
        <dd className="inspector-value mono">{task.estimate === null ? '—' : formatDuration(task.estimate)}</dd>
      </dl>
    </div>
  );
}

function LoadingInspector() {
  return (
    <div className="inspector-panel" aria-busy="true">
      {Array.from({ length: 6 }, (_, row) => (
        <Skeleton key={row} />
      ))}
    </div>
  );
}

export function MemoryInspector({ onChanged }: { onChanged: () => void }) {
  const { state, store } = useStore();
  const live = useConnection().state.status === 'live';
  const selection = state.memorySelection;
  const { loading, error } = state.memoryDetail;

  if (selection === null) {
    return <EmptyState title="Nothing selected" message="Pick a result to see it here." />;
  }
  const { doc, task, gone } = state.memoryDetail.data;
  if (!live && doc === null && task === null && gone !== true) return <NotReadYet name="This result" />;
  // Offline a read that got no answer says nothing of what is held.
  if (error !== null && live) {
    return (
      <>
        {/* What was typed for a task that is gone stays to copy or let go, whatever else is said here. */}
        {gone === true && task !== null && <GoneTask task={task} />}
        <ErrorState
        title="Could not load this result"
        error={error}
        onRetry={() =>
          void (selection.kind === 'doc'
            ? store.selectMemoryDoc(selection.id)
            : store.selectMemoryAnnotation(selection.id, selection.taskRef))
          }
        />
      </>
    );
  }
  if (doc === null && task === null) {
    if (loading) return <LoadingInspector />;
    if (gone === true) return <p role="status">This is gone: it was removed elsewhere before it could be read.</p>;
  }
  return selection.kind === 'doc' ? <DocInspector onChanged={onChanged} /> : <AnnotationInspector onChanged={onChanged} />;
}
