import type { TaskRow } from '../api/types';
import { useRoute } from '../shell/router';
import type { DashSet } from './panels';
import { selectCards, useStore } from './store';
import type { Cards } from './store';
import { INBOX } from './triage';
import type { Inbox } from './triage';
import { useHeld } from './useLiveRead';
import { useNow, usePageStopped } from './useNow';

/** The slot the dashboard's set is held in. */
export const DASH = 'dash';

export interface ShellFacts {
  cards: Cards;
  /** The running tasks that can be named; `cards.active` says how many there are, and never fewer. */
  running: TaskRow[];
  /** The time to read them by, and whether it stands still: what is shown is then not the last word. */
  now: number;
  stands: boolean;
}

/**
 * What the header and the sidebar show. On the dashboard all of it is of the
 * set the screen is drawn from, so the counts, the running card, the tiles, the
 * queue and the charts change together (D328), and the inbox's own count is that
 * of its list; elsewhere it is the summary's and the page's.
 */
export function useShell(): ShellFacts {
  const { state } = useStore();
  const { screen } = useRoute();
  const clock = useNow(30_000);
  const pageStopped = usePageStopped();
  const { data: set, fresh } = useHeld<DashSet>(DASH);
  const inbox = useHeld<Inbox>(INBOX).data;
  const triage = screen === 'triage' ? inbox?.total : undefined;
  const own =
    screen === 'dashboard' && set?.cards
      ? { cards: set.cards, rows: set.tasks, stopped: fresh ? null : set.at }
      : { cards: selectCards(state), rows: state.tasks.data, stopped: pageStopped };
  const running = own.rows.filter((row) => row.status === 'active' && row.active_since !== null);
  // The summary is read apart from the page: an older or failed one never hides a running row.
  const active = Math.max(own.cards.active, running.length);
  return { cards: { ...own.cards, active, triage: triage ?? own.cards.triage }, running, now: own.stopped ?? clock, stands: own.stopped !== null };
}
