import { useCallback, useEffect, useMemo, useRef } from 'react';

import { isRefusedQuery, PAGE_SIZE, pageKey } from '../api/baseline';
import { setLayout } from '../shell/layout';
import { useEscapeFallback } from '../shell/pane';
import { useShortcuts } from '../shell/shortcuts';
import type { Binding } from '../shell/shortcuts';
import { DEFAULT_ROUTE, useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';
import { AppliesLater, isPageBehind } from './AppliesLater';
import { FILTER_INPUT_ID, FilterField } from './FilterField';
import { setFilter, setPage, setSelection, setSort, SORT_KEYS, useScreenRoute } from './route';
import { pressPaneKey } from './paneFocus';
import { useWrites } from './paneWrites';
import { NewTaskForm } from './NewTaskForm';
import { NewTaskNews } from './NewTaskNews';
import { StateLegend } from './StateLegend';
import { TaskTable } from './TaskTable';
import { NoMatch, StoreEmpty } from './TasksEmpty';
import { useNewTaskForm } from './useNewTaskForm';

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
  const target = useScreenRoute();
  useCloseOnEmpty(target);
  useLastPage(target);

  const { state, store } = useStore();
  const { taskPage, tasks } = state;
  const { offers, writable } = useWrites();
  const canCreate = offers('task.add');
  const { start: newTask, creating, news, form } = useNewTaskForm(target.filter);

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
      { keys: 'n', run: () => (creating || (writable && canCreate)) && newTask() },
      {
        keys: 's',
        run: () => {
          if (!rowActionsFocused(sel) || pressPaneKey('s')) return;
          const row = state.tasks.data.find((candidate) => candidate.short_id === sel);
          if (row === undefined || !writable) return;
          void store.task.press(row, row.status === 'active' ? 'task.stop' : 'task.start');
        },
      },
      {
        keys: 'd',
        run: () => {
          if (!rowActionsFocused(sel) || pressPaneKey('d')) return;
          const row = state.tasks.data.find((candidate) => candidate.short_id === sel);
          if (row === undefined || !writable) return;
          void store.task.press(row, 'task.done');
        },
      },
    ],
    [atEnd, atStart, canCreate, creating, newTask, page, sel, state.tasks.data, store, writable],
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
  const behind = isPageBehind(store, target);
  const badFilter = isRefusedQuery(tasks.error) && !behind ? tasks.error : undefined;
  const empty = taskPage.store_empty ? (
    <StoreEmpty onNew={newTask} canWrite={writable && canCreate} />
  ) : tasks.loading || behind || badFilter !== undefined ? null : (
    <NoMatch filter={target.filter} onNew={writable && canCreate ? newTask : undefined} />
  );

  return (
    <div className="screen screen-wide tasks-screen">
      <div className="toolbar">
        <FilterField filter={target.filter} error={badFilter} />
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
            onClick={newTask}
          >
            <Icon name="plus" />
            New <Kbd keys="n" />
          </Button>
        )}
      </div>
      {creating && <NewTaskForm {...form} />}
      <NewTaskNews {...news} />
      {badFilter !== undefined && tasks.data.length > 0 && (
        <p className="last-valid mono">Showing the last result that loaded, kept until the filter is fixed.</p>
      )}
      <AppliesLater behind={behind} />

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
          <StateLegend />
        </>
      )}
    </div>
  );
}
