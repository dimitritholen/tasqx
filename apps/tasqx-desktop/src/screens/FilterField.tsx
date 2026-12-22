import { useId, useState } from 'react';

import type { ApiError } from '../api/envelope';
import { formatRoute } from '../shell/router';
import { Icon } from '../ui/icons';
import { Kbd } from '../ui/primitives';
import { setFilter } from './route';
import { SAVED_VIEWS, viewOf } from './views';

/** Three terms of the filter DSL: the field's description, and its placeholder. */
const FILTER_HINT = 'Examples: @working, project:tasqx, due.before:today';

/** The one tab stop the `/` key and Esc's "leave the field" talk about. */
export const FILTER_INPUT_ID = 'tasks-filter';

/** The saved views. It stays while the filter changes, so the arrow keys go through all of them. */
function ViewPicker({ filter, describedBy }: { filter: string; describedBy: string }) {
  const view = viewOf(filter);
  return (
    <select
      className="view-picker"
      aria-label="Saved view"
      aria-describedby={view?.screen && describedBy}
      value={view?.id ?? 'custom'}
      onChange={(event) => {
        const next = SAVED_VIEWS.find((candidate) => candidate.id === event.target.value);
        if (next !== undefined) setFilter(next.filter);
      }}
    >
      {view === undefined && <option value="custom">Custom</option>}
      {SAVED_VIEWS.map((candidate) => (
        <option key={candidate.id} value={candidate.id}>
          {candidate.label}
        </option>
      ))}
    </select>
  );
}

/**
 * The filter as the user is spelling it. Keyed on the route's filter by its
 * caller, so arriving from a card or the back button remounts it on the new
 * term instead of leaving a half-typed one behind.
 */
function FilterInput({ filter, invalid, describedBy }: { filter: string; invalid: boolean; describedBy: string }) {
  const [draft, setDraft] = useState(filter);
  return (
    <input
      id={FILTER_INPUT_ID}
      className="filter-input"
      type="text"
      aria-label="Filter"
      aria-keyshortcuts="/"
      aria-invalid={invalid || undefined}
      aria-describedby={describedBy}
      placeholder="@working project:tasqx due.before:today"
      value={draft}
      spellCheck={false}
      autoComplete="off"
      onChange={(event) => setDraft(event.target.value)}
      onKeyDown={(event) => {
        if (event.key !== 'Enter') return;
        event.preventDefault();
        setFilter(draft.trim());
      }}
    />
  );
}

/** Over the table of a saved view that has a screen of its own: where its tasks can be decided on (D353). */
function InboxNote({ id }: { id: string }) {
  return (
    <p className="inbox-note" id={id}>
      Decide on these in the <a href={formatRoute({ screen: 'triage', query: {} })}>triage inbox</a> <Kbd keys="g i" />
    </p>
  );
}

/** The filter, with the saved-view picker inside the same field. */
export function FilterField({ filter, error }: { filter: string; error?: ApiError }) {
  const errorId = useId();
  const hintId = useId();
  const noteId = useId();
  return (
    <div className="filter-group">
      <div className="filter-field" data-invalid={error ? 'true' : undefined}>
        <Icon name="filter" />
        <ViewPicker filter={filter} describedBy={noteId} />
        <FilterInput key={filter} filter={filter} invalid={error !== undefined} describedBy={error ? `${errorId} ${hintId}` : hintId} />
        <Kbd keys="/" />
      </div>
      <span className="sr-only" id={hintId}>
        {FILTER_HINT}
      </span>
      {error && (
        <p className="filter-error" id={errorId} role="alert">
          <Icon name="alert" />
          <span>
            <span className="mono">task.list → {error.code}:</span> {error.message}
          </span>
        </p>
      )}
      {viewOf(filter)?.screen === 'triage' && <InboxNote id={noteId} />}
    </div>
  );
}
