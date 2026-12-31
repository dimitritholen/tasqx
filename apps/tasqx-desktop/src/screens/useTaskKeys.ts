import { useMemo } from 'react';

import { useConnection } from '../api';
import { usePane } from '../shell/pane';
import { useShortcuts } from '../shell/shortcuts';
import type { Binding } from '../shell/shortcuts';
import { DONE } from '../state/bulkChange';
import { useStore } from '../state/store';
import { FILTER_INPUT_ID } from './FilterField';
import { pressPaneKey } from './paneFocus';
import { useWrites } from './paneWrites';
import { setPage } from './route';
import { chooseAll } from './selecting';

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

/** `s` and `d`: on the open task, or `d` as a question over all that are selected, which can be asked from anywhere. */
function useRowKeys(): Binding[] {
  const { state, store } = useStore();
  const { writable, can } = useWrites();
  const pane = usePane();
  const { sel } = state.route;
  const rows = state.tasks.data;
  const bulk = can('task.bulk', 'dry_run');
  return useMemo(() => {
    const { several } = store.task;
    const isOne = () => several.get().at === 'none';
    const press = (key: string, methodFor: (status: string) => string) => {
      if (!rowActionsFocused(sel) || pressPaneKey(key)) return;
      const row = rows.find((candidate) => candidate.short_id === sel);
      if (row !== undefined && writable) void store.task.press(row, methodFor(row.status));
    };
    const askDone = () => {
      if (several.get().at === 'reading') return;
      const fromPane = document.activeElement?.closest('.inspector') != null;
      // A daemon that cannot is said to be too old in the pane.
      if (!pane.shown) pane.open();
      if (bulk) several.ask(DONE, fromPane);
    };
    // Held down it is still the one press: what it was for may be over by its repeat.
    return [
      { keys: 's', run: ({ repeat }) => !repeat && isOne() && press('s', (status) => (status === 'active' ? 'task.stop' : 'task.start')) },
      { keys: 'd', run: ({ repeat }) => !repeat && (isOne() ? press('d', () => 'task.done') : askDone()) },
    ];
  }, [bulk, pane, rows, sel, store, writable]);
}

interface Screen {
  page: number;
  atEnd: boolean;
  /** Open the form for a new task; null where it cannot be. */
  newTask: (() => void) | null;
}

/** The keys of the Tasks screen. */
export function useTaskKeys({ page, atEnd, newTask }: Screen): void {
  const { store } = useStore();
  const { client } = useConnection();
  const rowKeys = useRowKeys();
  const bindings = useMemo<Binding[]>(
    () => [
      { keys: '[', run: () => page > 0 && setPage(page - 1) },
      { keys: ']', run: () => !atEnd && setPage(page + 1) },
      {
        keys: '/',
        run: (event) => {
          event.preventDefault();
          document.getElementById(FILTER_INPUT_ID)?.focus();
        },
      },
      { keys: 'n', run: () => newTask?.() },
      ...rowKeys,
      { keys: 'mod+a', run: () => void chooseAll(store, client) },
    ],
    [atEnd, client, newTask, page, rowKeys, store],
  );
  useShortcuts(bindings);
}
