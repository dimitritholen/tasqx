import { useEffect, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';

import { useConnection } from '../api';
import type { Note } from '../api/types';
import { localDate } from '../state/days';
import { DEFAULT_NOTE_FILTERS, noteHeadline } from '../state/notes';
import type { NoteFilters } from '../state/notes';
import { useStore } from '../state/store';
import { Button, EmptyState, ErrorState, Field, Pill, Skeleton } from '../ui/primitives';
import { AppliesLater, isSameQuestion } from './AppliesLater';
import { MEMORY_DEBOUNCE_MS } from './useMemoryQuery';
import { useForm, useWrites } from './paneWrites';
import { Dash } from './TaskTable';
import { useListEntry } from './useListEntry';
import { useRowGrid } from './useRowGrid';

/**
 * Notes (D241): a capture line, the daemon's own filters, and the list, driven
 * like the Memory Explorer's (`role=grid`, roving tabindex, j/k/Enter). The
 * open note's body and actions live in `NoteInspector`, in the shell's pane.
 */

const STATUS_OPTIONS: { value: NoteFilters['status']; label: string }[] = [
  { value: 'open', label: 'Open' },
  { value: 'archived', label: 'Archived' },
  { value: 'all', label: 'All' },
];

const COLUMNS = ['#', 'Note', 'Links', 'Status', 'Captured'];

const SKELETON_ROWS = 6;

function CaptureForm() {
  const { store } = useStore();
  const { writable } = useWrites();
  const { values, type, error, run } = useForm('note', 'a note', { body: '' }, { verbatim: ['body'] });

  function onSubmit(event: FormEvent): void {
    event.preventDefault();
    // Stored verbatim, as the engine keeps it; only an all-blank body is refused.
    if (values.body.trim() !== '') void run(async () => void (await store.addNote(values.body)));
  }

  return (
    <form className="notes-capture" onSubmit={onSubmit}>
      <Field label="Capture" hint={writable ? 'Enter saves it' : 'Paused while offline. What you type stays here.'} error={error?.message}>
        <input
          type="text"
          value={values.body}
          onChange={(event) => type('body', event.target.value)}
          placeholder="An idea, or a link to read later…"
        />
      </Field>
    </form>
  );
}

function NoteRows({ notes, onRetry }: { notes: Note[]; onRetry: () => void }) {
  const { state, store } = useStore();
  const { state: connection } = useConnection();
  const { loading, error } = state.notes;
  const selectedId = state.selectedNote?.id ?? null;
  const grid = useRowGrid(notes.map((note) => note.id), { keys: ['Enter'], run: (at) => store.selectNote(notes[at] ?? null) });
  const skeleton = error === null && loading && notes.length === 0;

  useListEntry(grid.refs, () => notes.findIndex((note) => note.id === selectedId));

  function placeholder(): ReactNode {
    if (error !== null) return <ErrorState title="Could not read notes" error={error} onRetry={onRetry} />;
    if (skeleton || notes.length > 0) return null;
    if (connection.status === 'disconnected' || connection.status === 'connecting') {
      return <EmptyState title="Not connected" message="Connect to the tasqx daemon to see your notes." />;
    }
    return <EmptyState title="No notes" message="Nothing matches here. Capture one above." />;
  }

  return (
    <div className="table-pane">
      <div
        className="memory-grid notes-grid"
        role="grid"
        aria-label="Notes"
        aria-busy={loading || connection.stale || undefined}
        onKeyDown={grid.onKeyDown}
      >
        <div className="memory-row notes-row memory-head" role="row">
          {COLUMNS.map((column) => (
            <span className="memory-cell" role="columnheader" key={column}>
              {column}
            </span>
          ))}
        </div>
        {skeleton &&
          Array.from({ length: SKELETON_ROWS }, (_, row) => (
            <div className="memory-row notes-row" role="row" key={row} aria-hidden="true">
              {COLUMNS.map((column) => (
                <span className="memory-cell" role="gridcell" key={column}>
                  <Skeleton />
                </span>
              ))}
            </div>
          ))}
        {!skeleton &&
          notes.map((note, at) => (
            <div
              className="memory-row notes-row"
              role="row"
              key={note.id}
              {...grid.row(at)}
              aria-selected={note.id === selectedId}
              onClick={() => store.selectNote(note)}
            >
              <span className="memory-cell mono" role="gridcell">
                {note.short_id}
              </span>
              <span className="memory-cell" role="gridcell">
                <span className="cell-title" title={note.body}>
                  {noteHeadline(note.body)}
                </span>
              </span>
              <span className="memory-cell" role="gridcell">
                {note.has_links ? <Pill status="active">link</Pill> : <Dash />}
              </span>
              <span className="memory-cell" role="gridcell">
                {note.promoted_to !== null ? (
                  <Pill status="done">promoted</Pill>
                ) : note.status === 'archived' ? (
                  <Pill status="backlog">archived</Pill>
                ) : (
                  <Pill status="pending">open</Pill>
                )}
              </span>
              <span className="memory-cell mono" role="gridcell">
                {localDate(note.created)}
              </span>
            </div>
          ))}
      </div>
      {placeholder()}
    </div>
  );
}

export function NotesScreen() {
  const { state, store } = useStore();
  const { state: connection } = useConnection();
  const [filters, setFilters] = useState<NoteFilters>(state.notes.data.filters ?? DEFAULT_NOTE_FILTERS);
  const live = connection.status === 'live';

  function patch(partial: Partial<NoteFilters>): void {
    setFilters((current) => ({ ...current, ...partial }));
  }

  useEffect(() => {
    if (!live) return;
    const timer = setTimeout(() => void store.runNotesQuery(filters), MEMORY_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [live, store, filters]);

  return (
    <div className="screen screen-wide">
      <p className="screen-lede">Quick capture: neither a task nor memory until you promote it.</p>

      <CaptureForm />

      <div className="filter-bar memory-filter-bar">
        <Field label="Search" hint="Any part of the text">
          <input
            type="text"
            value={filters.query}
            onChange={(event) => patch({ query: event.target.value })}
            placeholder="Search notes…"
          />
        </Field>
        <Field label="Show">
          <select
            value={filters.status}
            onChange={(event) => patch({ status: event.target.value as NoteFilters['status'] })}
          >
            {STATUS_OPTIONS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </Field>
        <label className="notes-links-toggle">
          <input type="checkbox" checked={filters.links} onChange={(event) => patch({ links: event.target.checked })} />{' '}
          Links only
        </label>
      </div>

      <AppliesLater behind={!isSameQuestion(filters, state.notes.data.filters)} />

      <NoteRows notes={state.notes.data.notes} onRetry={() => void store.runNotesQuery(filters)} />

      {state.notes.data.nextOffset !== null && (
        <div className="notes-more">
          <span className="muted">{`Showing ${state.notes.data.notes.length} of ${state.notes.data.total} notes`}</span>
          <Button size="sm" loading={state.notes.loading} onClick={() => void store.loadMoreNotes()}>
            Load more
          </Button>
        </div>
      )}
    </div>
  );
}
