import { refreshCounts, refreshPage } from '../api/baseline';
import type { ConnectionController } from '../api/connection';
import { addDays, startOfDay } from './days';
import type { DashboardStore } from './store';
import { tickClocks } from './useNow';

const DAY = 86_400_000;
/** Just past the moment, so the daemon's clock has passed it too. */
const TURN_SLACK_MS = 100;

/**
 * The next moment that changes a figure without any event (D328): an open
 * deadline passes, the UTC day ends and its dates are late, or the day here
 * ends and "the last 7 days" are seven others.
 */
export function nextTurn(now: number, nextDue: string | null): number {
  const due = nextDue === null ? Number.POSITIVE_INFINITY : Date.parse(nextDue);
  return Math.min(due > now ? due : Number.POSITIVE_INFINITY, (Math.floor(now / DAY) + 1) * DAY, addDays(startOfDay(now), 1));
}

/**
 * Re-read what a passing moment changed, at that moment (D328). Armed again by
 * every answer to the counts, which brings the next deadline. The result stops it.
 */
export function watchTurn(controller: ConnectionController, store: DashboardStore): () => void {
  let turn: ReturnType<typeof setTimeout> | undefined;
  let spent: string | null = null;
  let armedFor = store.getState().summary.data;

  function onTurn(): void {
    tickClocks();
    spent = armedFor.nextDue;
    arm();
    if (controller.getState().status !== 'live') return;
    void refreshPage(controller.client, store);
    void refreshCounts(controller.client, store);
    store.reads.stale('charts');
  }

  function arm(): void {
    clearTimeout(turn);
    const now = Date.now();
    // One that passed while the counts were on their way is due at once, but only the first time.
    const passed = armedFor.nextDue !== null && armedFor.nextDue !== spent && Date.parse(armedFor.nextDue) <= now;
    if (passed) spent = armedFor.nextDue;
    turn = setTimeout(onTurn, (passed ? 0 : nextTurn(now, armedFor.nextDue) - now) + TURN_SLACK_MS);
  }

  const unsubscribe = store.subscribe(() => {
    const { data } = store.getState().summary;
    if (data === armedFor) return;
    armedFor = data;
    arm();
  });
  return () => {
    unsubscribe();
    clearTimeout(turn);
  };
}
