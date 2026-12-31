import { useEffect, useSyncExternalStore } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { toApiError } from '../api/envelope';
import { isMac } from '../platform';
import { usePane } from '../shell/pane';
import { currentRoute } from '../shell/router';
import { MOST, readListed } from '../state/bulk';
import { BULK } from '../state/bulkChange';
import { FORM } from '../state/paneFields';
import type { Picked, Several } from '../state/selection';
import { useStore } from '../state/store';
import type { DashboardStore, RouteState } from '../state/store';
import { routeStateOf, setSelection } from './route';

/** Choosing one or several tasks in the list, and what stays selected when the list changes (D397). */

/** `one` is what a plain click does; `add` also takes out; `range` goes on from the row chosen last. */
export type Choice = 'one' | 'add' | 'range';

export function useSeveral(): Several {
  const { several } = useStore().store.task;
  return useSyncExternalStore(several.subscribe, several.get);
}

/** The key that is held for a chord: ⌘ on macOS, where Ctrl with a click is the right click. */
export const isModHeld = (event: { ctrlKey: boolean; metaKey: boolean }): boolean => (isMac() ? event.metaKey : event.ctrlKey);

/** What a click with these keys held chooses; null for one that is no choice. */
export function choiceOf(event: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }): Choice | null {
  if (event.shiftKey) return 'range';
  if (isModHeld(event)) return 'add';
  return isMac() && event.ctrlKey ? null : 'one';
}

/** The open task, which a choice of more starts from. It can be on another page than the one shown. By the address: the store follows that later. */
function openTask(store: DashboardStore): Picked[] {
  const { tasks, selected } = store.getState();
  const { sel } = routeStateOf(currentRoute().query);
  const open = [...tasks.data, selected.data].find((task) => task !== null && task.short_id === sel);
  return open == null ? [] : [open];
}

function open(store: DashboardStore, shortId: number | null): void {
  store.task.several.clear(shortId);
  setSelection(shortId);
}

/** The reader lets the selection go, and with it what was typed for it: only this and sending it ends that. */
export function letGo(store: DashboardStore): void {
  store.task.several.clear();
  store.fields.discard(BULK, FORM);
}

/** Escape: one step back, and out of the selection as the last. Whether there was one. */
export function stepBack(store: DashboardStore): boolean {
  const { several } = store.task;
  if (several.back()) return true;
  if (several.get().at !== 'several') return false;
  letGo(store);
  return true;
}

/** One that is left is the open task, as after a click on it. */
function openLast(store: DashboardStore, rows: Picked[]): void {
  if (rows.length === 1) open(store, rows[0]!.short_id);
}

/** Select up to the row `at` of `page`; a new range starts at `near`. */
export function stretch(store: DashboardStore, page: Picked[], at: number, near = at): void {
  openLast(store, store.task.several.stretch(page, at, openTask(store), near));
}

/** Choose the row `at` of `page`. */
export function choose(store: DashboardStore, page: Picked[], at: number, choice: Choice): void {
  const row = page[at]!;
  if (choice === 'one') return open(store, row.short_id);
  if (choice === 'range') return stretch(store, page, at);
  const rows = store.task.several.toggle(row, openTask(store));
  if (rows.length === 0) open(store, null);
  openLast(store, rows);
}

/** Select everything the filter gives, on all pages. */
export async function chooseAll(store: DashboardStore, client: ApiClient): Promise<void> {
  // By the address, as `openTask`: the read is of the view that the reader sees.
  const view = routeStateOf(currentRoute().query);
  try {
    const rows = await store.task.several.all(() => readListed(client, view, MOST));
    if (rows !== null) openLast(store, rows);
  } catch (err) {
    store.task.steps.refuse(toApiError(err).message);
  }
}

/** Take one task out from within the question, which then is about the rest. Whether there is a rest to ask about. */
export function takeOut(store: DashboardStore, id: string): boolean {
  const { several } = store.task;
  const rows = several.keep(several.get().rows.filter((row) => row.id !== id));
  openLast(store, rows);
  return rows.length > 1;
}

/** Read the list again and let go of what is not in it any more. Answers what is still selected. */
export async function keepListed(store: DashboardStore, client: ApiClient): Promise<Picked[]> {
  const { filter, sort } = store.getRoute();
  const { several } = store.task;
  const listed = await readListed(client, { filter, sort });
  // Of the filter before this one: the read for the new one is on its way.
  const { at, rows: held } = several.get();
  // Or a choice since: then this read is not about it.
  if (store.getRoute().filter !== filter || at === 'none' || at === 'reading') return held;
  const rows = several.keep(listed);
  openLast(store, rows);
  return rows;
}

/**
 * Hold the selection to the list while there is one: a read when it begins, on
 * another filter, after a lost connection and after events, one at a time. Not
 * under an open question, whose yes the revisions guard. It ends with the
 * screen, and when another task is opened.
 */
export function useKeptSelection({ filter, sort, sel }: RouteState): void {
  const { store } = useStore();
  const { state, client } = useConnection();
  const { shown } = usePane();
  const holds = useSeveral().at === 'several' && state.status === 'live';

  const order = sort.join();
  useEffect(() => () => store.task.several.endReading(), [filter, order, store]);
  useEffect(() => () => store.task.several.endAsking(), [filter, store]);
  // Nobody sees a question whose pane is closed.
  useEffect(() => {
    if (!shown) store.task.several.endAsking();
  }, [shown, store]);
  useEffect(() => {
    if (!holds) return;
    const read = () =>
      void store.reads.run('selection', async () => {
        if (store.task.several.get().at === 'several') await keepListed(store, client);
      });
    read();
    return store.reads.watch('page', read);
  }, [client, filter, holds, store]);
  useEffect(() => store.task.several.opened(sel), [sel, store]);
  useEffect(() => () => store.task.several.clear(), [store]);
}
