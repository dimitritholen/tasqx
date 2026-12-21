import { refreshCounts, refreshPage, refreshProjects } from '../api/baseline';
import { staleAfter } from '../api/changes';
import { applyEvent, type ConnectionController, type TimerHandle } from '../api/connection';
import { isTaskChangedEvent, type EventFrame } from '../api/envelope';
import type { DashboardStore } from './store';

/**
 * The daemon's pushes, turned into re-reads. A `task.changed` frame carries no
 * fields, only what changed and its `_rev`, so nothing is patched from it:
 * `STALE_AFTER` says what each op makes out of date, and those things are
 * read again, debounced, because a bulk change is a burst of events and not a
 * burst of requests (D307).
 */

/** One burst of events costs one read of each thing it made out of date. */
export const REFRESH_DEBOUNCE_MS = 300;
/** Events that never pause may not hold a refresh off for longer than this. */
export const REFRESH_MAX_WAIT_MS = 2000;

export interface EventDeps {
  setTimeout?: (fn: () => void, ms: number) => TimerHandle;
  clearTimeout?: (handle: TimerHandle) => void;
}

/** Wire the controller's event stream into the store; the result detaches it. */
export function attachEvents(
  controller: ConnectionController,
  store: DashboardStore,
  deps: EventDeps = {},
): () => void {
  const setTimer = deps.setTimeout ?? ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = deps.clearTimeout ?? ((handle) => clearTimeout(handle));
  const cancels: (() => void)[] = [];

  /**
   * One trailing-edge debounce: a burst of calls runs `fn` once,
   * REFRESH_DEBOUNCE_MS after the last, or REFRESH_MAX_WAIT_MS after the first
   * when the calls keep coming.
   */
  function debounced(fn: () => void): () => void {
    let timer: TimerHandle | null = null;
    let last: TimerHandle | null = null;
    const clear = (): void => {
      if (timer !== null) clearTimer(timer);
      if (last !== null) clearTimer(last);
      timer = last = null;
    };
    const run = (): void => {
      clear();
      fn();
    };
    cancels.push(clear);
    return () => {
      if (timer !== null) clearTimer(timer);
      timer = setTimer(run, REFRESH_DEBOUNCE_MS);
      last ??= setTimer(run, REFRESH_MAX_WAIT_MS);
    };
  }

  const refresh = {
    page: debounced(() => void refreshPage(controller.client, store)),
    counts: debounced(() => void refreshCounts(controller.client, store)),
    projects: debounced(() => void refreshProjects(controller.client, store)),
    // A note's event carries no body, so the Notes list is re-read whole (D241).
    notes: debounced(() => void store.reloadNotes().catch(() => undefined)),
    // Read only while a screen that shows them is up (D328).
    charts: debounced(() => store.reads.stale('charts')),
    activity: debounced(() => store.reads.stale('activity')),
  };

  // The task open when the event came, not when the timer fires: one opened
  // since was read after the event and needs no second read. A draft is not
  // touched — the new server copy lands beside it and the conflict panel
  // compares the two.
  let subject: number | null = null;
  const refreshOpen = debounced(() => {
    if (subject !== null && store.getRoute().sel === subject) void store.revalidateOpen(subject);
  });

  function handle(event: EventFrame): void {
    // A gap, a frame it cannot read or an op it does not know never reaches
    // here: the controller turns those into a resync.
    if (!isTaskChangedEvent(event)) return;
    for (const what of staleAfter(event.data) ?? []) {
      if (what === 'open' || (what === 'detail' && isBehind(event))) {
        subject = store.getRoute().sel;
        refreshOpen();
      } else if (what !== 'detail') refresh[what]();
    }
  }

  /**
   * Whether the event names the open task and its detail does not hold the
   * change yet. The page has no revision to compare: a row this window
   * re-read after its own write is current on a page it should have left.
   */
  function isBehind(event: EventFrame): boolean {
    const { route, selected } = store.getState();
    if (!isTaskChangedEvent(event) || route.sel === null || event.data.short_id !== route.sel) return false;
    const rev = selected.data?.short_id === route.sel ? selected.data._rev : undefined;
    return applyEvent({ rev }, event) !== 'ignore';
  }

  const off = controller.onEvent(handle);
  return () => {
    off();
    for (const cancel of cancels) cancel();
  };
}
