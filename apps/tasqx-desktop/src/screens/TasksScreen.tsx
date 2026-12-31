import { useCallback, useEffect, useRef } from 'react';

import { isRefusedQuery, PAGE_SIZE, pageKey } from '../api/baseline';
import { setLayout } from '../shell/layout';
import { useEscapeFallback } from '../shell/pane';
import { DEFAULT_ROUTE, useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';
import { AppliesLater, isPageBehind } from './AppliesLater';
import { FilterField } from './FilterField';
import { setFilter, setPage, setSelection, useScreenRoute } from './route';
import { useWrites } from './paneWrites';
import { NewTaskForm } from './NewTaskForm';
import { NewTaskNews } from './NewTaskNews';
import { SortField } from './SortField';
import { StateLegend } from './StateLegend';
import { TaskTable } from './TaskTable';
import { NoMatch, StoreEmpty } from './TasksEmpty';
import { useKeptSelection } from './selecting';
import { useNewTaskForm } from './useNewTaskForm';
import { useTaskKeys } from './useTaskKeys';

/**
 * The backlog, filtered and ordered. Filter, sort, page and selection are the
 * hash query and nothing else, so a link to this screen is a link to exactly
 * these rows, and the store re-reads the page whenever one of them moves.
 */

/** "1–50 of 312" — where this page sits in the result, in the server's numbers. */
export function pageLabel(offset: number, count: number, total: number): string {
  if (total === 0) return 'No tasks';
  return `${offset + 1}–${offset + count} of ${total}`;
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
  const { start: newTask, creating, news, form } = useNewTaskForm(target);

  const page = target.page;
  const atStart = page === 0;
  const atEnd = taskPage.next_offset === null;
  useTaskKeys({ page, atEnd, newTask: creating || (writable && canCreate) ? newTask : null });
  useKeptSelection(target);

  // The last links of the Esc chain on this screen: a selection of several, then a filter that is not the default.
  const clearOne = useCallback(() => {
    const { several } = store.task;
    if (several.get().rows.length > 0) {
      several.clear();
      return true;
    }
    if (target.filter === DEFAULT_ROUTE.filter) return false;
    setFilter(DEFAULT_ROUTE.filter);
    return true;
  }, [store, target.filter]);
  useEscapeFallback(clearOne);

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
        <SortField sort={target.sort[0] ?? ''} />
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
