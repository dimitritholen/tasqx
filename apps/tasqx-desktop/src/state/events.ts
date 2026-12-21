import { refreshCounts, refreshPage, refreshProjects } from '../api/baseline';
import { staleAfter } from '../api/changes';
import { applyEvent, type ConnectionController, type TimerHandle } from '../api/connection';
import { isTaskChangedEvent, type EventFrame } from '../api/envelope';
import { addDays, startOfDay } from './history';
import type { DashboardStore } from './store';
import { tickClocks } from './useNow';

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

const DAY = 86_400_000;

/**
 * The next moment that changes a figure without any event (D328): an open
 * deadline passes, the UTC day ends and its dates are late, or the day here
 * ends and "the last 7 days" are seven others.
 */
export function nextTurn(now: number, nextDue: string | null): number {
  const due = nextDue === null ? Number.POSITIVE_INFINITY : Date.parse(nextDue);
  return Math.min(due > now ? due : Number.POSITIVE_INFINITY, (Math.floor(now / DAY) + 1) * DAY, addDays(startOfDay(now), 1));
}
/** Just past the moment, so the daemon's clock has passed it too. */
const TURN_SLACK_MS = 100;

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

  // Armed again by every answer to the counts, which brings the next deadline.
  let turn: TimerHandle | null = null;
  let spent: string | null = null;
  let armedFor = store.getState().summary.data;
  function arm(): void {
    if (turn !== null) clearTimer(turn);
    const now = Date.now();
    // One that passed while the counts were on their way is due at once, but only the first time.
    const passed = armedFor.nextDue !== null && armedFor.nextDue !== spent && Date.parse(armedFor.nextDue) <= now;
    if (passed) spent = armedFor.nextDue;
    turn = setTimer(
      () => {
        tickClocks();
        spent = armedFor.nextDue;
        arm();
        if (controller.getState().status !== 'live') return;
        void refreshPage(controller.client, store);
        void refreshCounts(controller.client, store);
        store.reads.stale('charts');
      },
      (passed ? 0 : nextTurn(now, armedFor.nextDue) - now) + TURN_SLACK_MS,
    );
  }
  const unsubscribe = store.subscribe(() => {
    const { data } = store.getState().summary;
    if (data === armedFor) return;
    armedFor = data;
    arm();
  });

  const off = controller.onEvent(handle);
  return () => {
    off();
    unsubscribe();
    if (turn !== null) clearTimer(turn);
    for (const cancel of cancels) cancel();
  };
}
