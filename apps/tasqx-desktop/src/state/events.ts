import { refreshCounts, refreshPage, refreshProjects } from '../api/baseline';
import { staleAfter } from '../api/changes';
import type { Stale } from '../api/changes';
import { applyEvent, type ConnectionController } from '../api/connection';
import { isTaskChangedEvent, type EventFrame } from '../api/envelope';
import { debounced } from './debounce';
import type { DashboardStore } from './store';
import { watchTurn } from './turn';

/**
 * The daemon's pushes, turned into re-reads. A `task.changed` frame carries no
 * fields, only what changed and its `_rev`, so nothing is patched from it:
 * `STALE_AFTER` says what each op makes out of date, and those things are
 * read again, debounced, because a bulk change is a burst of events and not a
 * burst of requests (D307).
 */

/** What re-reads each thing an event can make out of date; the open task has its own rule. */
function refreshers(controller: ConnectionController, store: DashboardStore): Record<Exclude<Stale, 'open' | 'detail'>, () => void> {
  return {
    page: () => void refreshPage(controller.client, store),
    counts: () => void refreshCounts(controller.client, store),
    projects: () => void refreshProjects(controller.client, store),
    // A note's event carries no body, so the Notes list is re-read whole (D241).
    notes: () => void store.reloadNotes().catch(() => undefined),
    // Read only while a screen that shows them is up (D328).
    charts: () => store.reads.stale('charts'),
    activity: () => store.reads.stale('activity'),
  };
}

/** Wire the controller's event stream into the store; the result detaches it. */
export function attachEvents(controller: ConnectionController, store: DashboardStore): () => void {
  // The task open when the event came, not when the timer fires: one opened
  // since was read after the event and needs no second read. A draft is not
  // touched — the new server copy lands beside it and the conflict panel
  // compares the two.
  let subject: number | null = null;
  const open = debounced(() => {
    if (subject !== null && store.getRoute().sel === subject) void store.revalidateOpen(subject);
  });
  const refresh = new Map(Object.entries(refreshers(controller, store)).map(([what, read]) => [what, debounced(read)]));

  function handle(event: EventFrame): void {
    // A gap, a frame it cannot read or an op it does not know never reaches
    // here: the controller turns those into a resync.
    if (!isTaskChangedEvent(event)) return;
    for (const what of staleAfter(event.data) ?? []) {
      if (what === 'open' || (what === 'detail' && isBehind(store, event))) {
        subject = store.getRoute().sel;
        open.call();
      } else refresh.get(what)?.call();
    }
  }

  const offs = [controller.onEvent(handle), watchTurn(controller, store), open.cancel, ...[...refresh.values()].map((one) => one.cancel)];
  return () => offs.forEach((off) => off());
}

/**
 * Whether the event names the open task and its detail does not hold the
 * change yet. The page has no revision to compare: a row this window
 * re-read after its own write is current on a page it should have left.
 */
function isBehind(store: DashboardStore, event: EventFrame): boolean {
  const { route, selected } = store.getState();
  if (!isTaskChangedEvent(event) || route.sel === null || event.data.short_id !== route.sel) return false;
  const rev = selected.data?.short_id === route.sel ? selected.data._rev : undefined;
  return applyEvent({ rev }, event) !== 'ignore';
}
