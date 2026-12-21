import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';

import { useConnection } from '../api';
import { isRefusedQuery, PAGE_SIZE, pageKey } from '../api/baseline';
import type { ApiError } from '../api/envelope';
import { setLayout } from '../shell/layout';
import { usePane, useEscapeFallback } from '../shell/pane';
import { useRoute } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import type { Binding } from '../shell/shortcuts';
import { DEFAULT_ROUTE, useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';
import { isPlainConjunction, NO_PREFILL, prefillOf, screenRouteState, setFilter, setPage, setSelection, setSort, SORT_KEYS, useRouteSync } from './route';
import type { Prefill } from './route';
import { NewTaskForm, useSupports } from './TaskEditing';
import { TaskTable } from './TaskTable';
import { useDoneWindow } from './useDoneWindow';
import { SAVED_VIEWS, viewOf } from './views';

/**
 * The backlog, filtered and ordered. Filter, sort, page and selection are the
 * hash query and nothing else, so a link to this screen is a link to exactly
 * these rows, and the store re-reads the page whenever one of them moves.
 */

const SORT_LABELS: Record<(typeof SORT_KEYS)[number], string> = {
  urgency: 'Urgency',
  short_id: 'ID',
  priority: 'Priority',
  due: 'Due',
  created: 'Created',
  modified: 'Modified',
  title: 'Title',
  tokens: 'Tokens',
};

/** The eight sort keys, each way round. */
const SORT_OPTIONS = SORT_KEYS.flatMap((key) => [
  { value: key, label: `${SORT_LABELS[key]} ↑` },
  { value: `-${key}`, label: `${SORT_LABELS[key]} ↓` },
]);

/** "1–50 of 312" — where this page sits in the result, in the server's numbers. */
export function pageLabel(offset: number, count: number, total: number): string {
  if (total === 0) return 'No tasks';
  return `${offset + 1}–${offset + count} of ${total}`;
}

/** Three terms of the filter DSL: the field's description, and its placeholder. */
const FILTER_HINT = 'Examples: @working, project:tasqx, due.before:today';

/** The one tab stop the `/` key and Esc's "leave the field" talk about. */
export const FILTER_INPUT_ID = 'tasks-filter';

/**
 * The filter as the user is spelling it, with the saved-view picker inside the
 * same field. Keyed on the route's filter by its caller, so arriving from a
 * card or the back button remounts it on the new term instead of leaving a
 * half-typed one behind.
 */
function FilterField({ filter, error }: { filter: string; error?: ApiError }) {
  const [draft, setDraft] = useState(filter);
  const view = viewOf(filter);
  const errorId = useId();
  const hintId = useId();
  return (
    <div className="filter-group">
      <div className="filter-field" data-invalid={error ? 'true' : undefined}>
        <Icon name="filter" />
        <select
          className="view-picker"
          aria-label="Saved view"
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
        <input
          id={FILTER_INPUT_ID}
          className="filter-input"
          type="text"
          aria-label="Filter"
          aria-keyshortcuts="/"
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? `${errorId} ${hintId}` : hintId}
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
    </div>
  );
}

function NoMatch({ filter, onNew }: { filter: string; onNew?: (prefill: Prefill) => void }) {
  const prefill = prefillOf(filter);
  const named = [...(prefill.project === undefined ? [] : [prefill.project]), ...prefill.tags.map((tag) => `+${tag}`)];
  return (
    <div className="empty-state" role="status">
      <div className="empty-mark" aria-hidden="true">
        <Icon name="filter" />
      </div>
      <h2>No task matches this filter</h2>
      <p>
        <span className="mono">{filter}</span> returned nothing. The store has tasks; this filter excludes all of them.
      </p>
      <div className="empty-actions">
        <Button aria-keyshortcuts="Escape" onClick={() => setFilter(DEFAULT_ROUTE.filter)}>
          Clear filter <Kbd keys="Esc" />
        </Button>
        <Button variant="ghost" aria-keyshortcuts="/" onClick={() => document.getElementById(FILTER_INPUT_ID)?.focus()}>
          Edit filter <Kbd keys="/" />
        </Button>
        {onNew && (
          <Button variant="primary" onClick={() => onNew(prefill)}>
            <Icon name="plus" />
            {named.length === 0 ? 'New task' : `New task in ${named.join(', ')}`}
          </Button>
        )}
      </div>
      {onNew && (
        <p className="empty-note">
          {isPlainConjunction(filter)
            ? 'New task prefills only project and tags from the filter; never dates, status or priority.'
            : 'This filter has quotes, a group or or, so a new task starts blank.'}
        </p>
      )}
    </div>
  );
}

function StoreEmpty({ onNew, canWrite }: { onNew: () => void; canWrite: boolean }) {
  return (
    <div className="empty-state" role="status">
      <div className="empty-mark" aria-hidden="true">
        <Icon name="tasks" />
      </div>
      <h2>No tasks yet</h2>
      <p>The store has no tasks at all. Add one here or from any terminal; agents add theirs through MCP.</p>
      <div className="empty-actions">
        {canWrite && (
          <Button variant="primary" aria-keyshortcuts="n" onClick={onNew}>
            <Icon name="plus" />
            New task <Kbd keys="n" />
          </Button>
        )}
      </div>
      <code className="cli-sample">
        <span className="cli-prompt" aria-hidden="true">
          ${' '}
        </span>
        tasqx add "Ship the pricing page" project:website
      </code>
    </div>
  );
}

/** "▶ running ⊘ blocked ⧗ waiting": what the rail's marks mean, under the table. */
function Legend() {
  return (
    <p className="state-legend">
      <span>
        <span className="rail-run">▶</span> running
      </span>
      <span>
        <span className="rail-blocked">⊘</span> blocked (unmet dependency)
      </span>
      <span>
        <span className="rail-wait">⧗</span> waiting
      </span>
      <span>no mark · pending</span>
      <span>triage, backlog, done and cancelled show their word in the Due cell</span>
    </p>
  );
}

/**
 * Row actions act on the selection only while focus is in the list or the
 * pane (D307): keys belong to the focused mode, so a d pressed on the sidebar
 * or a toolbar button completes nothing.
 */
/**
 * Row commands (`d`, `s`) act on the selected task only where focus is on it
 * (D307): on its own row in the list, or in the pane while the pane shows that
 * task. Focus on another row, a header, the sidebar or a pane still loading
 * another task acts on nothing.
 */
function rowActionsFocused(sel: number | null): boolean {
  const active = document.activeElement;
  if (sel === null || !(active instanceof HTMLElement)) return false;
  const scope = active.closest('[data-row-actions]');
  if (scope === null) return false;
  const subject =
    scope.getAttribute('role') === 'grid'
      ? active.closest('[role="row"][data-short-id]')?.getAttribute('data-short-id')
      : scope.querySelector('[data-task-subject]')?.getAttribute('data-task-subject');
  return subject === String(sel);
}

/**
 * A new filter, sort or page that comes back empty leaves nothing to read, so
 * the pane closes and the selection goes (D307): the pane does not stand open
 * beside "no match", and a later click selects in place without reopening it.
 * Only a change of query does this; a link to a task outside the page it
 * opens on keeps its pane. Focus stays where it is, in the filter field.
 */
function useCloseOnEmpty(target: { filter: string; sort: string[]; page: number; sel: number | null }): void {
  const { state, store } = useStore();
  const key = pageKey(target);
  const settled = useRef(key);
  useEffect(() => {
    if (key === settled.current) return;
    // Only a successful answer to this very query decides: rows for an older
    // one, a read still out, or a failure leave the pane as it is.
    const now = store.getState();
    if (now.taskPage.query !== key || now.tasks.loading || now.tasks.error !== null) return;
    settled.current = key;
    // Rows, or a page past the end, which `useLastPage` moves back.
    if (now.tasks.data.length > 0 || now.taskPage.total > 0) return;
    setLayout({ inspectorOpen: false });
    if (target.sel !== null) setSelection(null);
  }, [key, state.tasks, store, target.sel]);
}

/**
 * A page past the end has rows before it, not none (D307): completing the one
 * task on the last page empties it, and "no match" would be wrong.
 */
function useLastPage(target: { filter: string; sort: string[]; page: number }): void {
  const { state } = useStore();
  const { tasks, taskPage } = state;
  const past =
    target.page > 0 &&
    taskPage.query === pageKey(target) &&
    !tasks.loading &&
    tasks.error === null &&
    tasks.data.length === 0 &&
    taskPage.total > 0;
  const last = Math.ceil(taskPage.total / PAGE_SIZE) - 1;
  useEffect(() => {
    if (past) setPage(last);
  }, [last, past]);
}

export function TasksScreen() {
  const route = useRoute();
  const target = screenRouteState(route)!;
  useRouteSync(target);
  useCloseOnEmpty(target);
  useLastPage(target);
  useDoneWindow(target.filter);

  const { state, store } = useStore();
  const { state: connection } = useConnection();
  const { taskPage, tasks } = state;
  const supports = useSupports();
  const pane = usePane();
  const [creating, setCreating] = useState(false);
  const [prefill, setPrefill] = useState<Prefill>(NO_PREFILL);
  const newTask = useCallback((from: Prefill = NO_PREFILL) => {
    setPrefill(from);
    setCreating(true);
  }, []);
  const writable = connection.status === 'live';
  const canCreate = supports('task.add');

  const page = target.page;
  const atStart = page === 0;
  const atEnd = taskPage.next_offset === null;
  const sel = state.route.sel;
  const bindings = useMemo<Binding[]>(
    () => [
      { keys: '[', run: () => !atStart && setPage(page - 1) },
      { keys: ']', run: () => !atEnd && setPage(page + 1) },
      {
        keys: '/',
        run: (event) => {
          event.preventDefault();
          document.getElementById(FILTER_INPUT_ID)?.focus();
        },
      },
      { keys: 'n', run: () => writable && canCreate && newTask() },
      {
        keys: 's',
        run: () => {
          if (!rowActionsFocused(sel)) return;
          const row = state.tasks.data.find((candidate) => candidate.short_id === sel);
          if (row === undefined || !writable) return;
          void store.taskAction(row.short_id, row.status === 'active' ? 'task.stop' : 'task.start').catch(() => undefined);
        },
      },
      {
        keys: 'd',
        run: () => {
          if (!rowActionsFocused(sel)) return;
          if (sel === null || !writable) return;
          void store.taskAction(sel, 'task.done').catch(() => undefined);
        },
      },
    ],
    [atEnd, atStart, canCreate, newTask, page, sel, state.tasks.data, store, writable],
  );
  useShortcuts(bindings);

  // The last link of the Esc chain on this screen: a filter that is not the default is cleared.
  const clearFilter = useCallback(() => {
    if (target.filter === DEFAULT_ROUTE.filter) return false;
    setFilter(DEFAULT_ROUTE.filter);
    return true;
  }, [target.filter]);
  useEscapeFallback(clearFilter);

  const blockedShown = tasks.data.filter((row) => row.blocked).length;
  const badFilter = isRefusedQuery(tasks.error) ? tasks.error : undefined;
  const empty = taskPage.store_empty ? (
    <StoreEmpty onNew={() => newTask()} canWrite={writable && canCreate} />
  ) : tasks.loading || badFilter !== undefined ? null : (
    <NoMatch
      filter={target.filter}
      onNew={writable && canCreate ? newTask : undefined}
    />
  );

  return (
    <div className="screen screen-wide tasks-screen">
      <div className="toolbar">
        <FilterField key={target.filter} filter={target.filter} error={badFilter} />
        <label className="sort-field">
          <span className="sort-label">Sort</span>
          <select aria-label="Sort" value={target.sort[0] ?? ''} onChange={(event) => setSort(event.target.value)}>
            {SORT_OPTIONS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </label>
        {canCreate && !creating && (
          <Button
            variant="primary"
            disabled={!writable}
            aria-label="New task"
            aria-keyshortcuts="n"
            onClick={() => newTask()}
          >
            <Icon name="plus" />
            New <Kbd keys="n" />
          </Button>
        )}
      </div>
      {creating && (
        <NewTaskForm
          prefill={prefill}
          onClose={() => setCreating(false)}
          // A new task opens where it can be read and edited.
          onCreated={() => pane.open(null)}
        />
      )}
      {badFilter !== undefined && tasks.data.length > 0 && (
        <p className="last-valid mono">Showing the last result that loaded, kept until the filter is fixed.</p>
      )}

      <TaskTable label="Tasks" empty={empty} />

      {tasks.data.length > 0 && (
        <>
          <footer className="pager">
            <span className="mono">{pageLabel(taskPage.offset, tasks.data.length, taskPage.total)}</span>
            {blockedShown > 0 && <span className="mono">· {blockedShown} blocked shown</span>}
            <span className="pager-spacer" />
            <Button size="sm" disabled={atStart} aria-keyshortcuts="[" onClick={() => setPage(page - 1)}>
              Previous <Kbd keys="[" />
            </Button>
            <Button size="sm" disabled={atEnd} aria-keyshortcuts="]" onClick={() => setPage(page + 1)}>
              Next <Kbd keys="]" />
            </Button>
          </footer>
          <Legend />
        </>
      )}
    </div>
  );
}
