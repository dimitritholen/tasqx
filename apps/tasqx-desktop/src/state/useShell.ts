import type { TaskRow } from '../api/types';
import { useRoute } from '../shell/router';
import type { DashSet } from './panels';
import { selectCards, useStore } from './store';
import type { Cards } from './store';
import { drawnAt, useHeld } from './useLiveRead';
import { useNow, usePageNow } from './useNow';

/** The slot the dashboard's set is held in. */
export const DASH = 'dash';

export interface ShellFacts {
  cards: Cards;
  /** The running tasks that can be named; `cards.active` says how many there are. */
  running: TaskRow[];
  /** The time to read them by, and whether it stands still: what is shown is then not the last word. */
  now: number;
  stands: boolean;
}

/**
 * What the header and the sidebar show. On the dashboard all of it is of the
 * set the screen is drawn from, so the counts, the running card, the tiles, the
 * queue and the charts change together (D328); elsewhere it is the summary's
 * and the page's.
 */
export function useShell(): ShellFacts {
  const { state } = useStore();
  const { screen } = useRoute();
  const clock = useNow(30_000);
  const pageNow = usePageNow(clock);
  const held = useHeld<DashSet>(DASH);
  const cards = screen === 'dashboard' ? held.data?.cards : null;
  const own = cards ? { cards, rows: held.data!.tasks, now: drawnAt(held, clock) } : { cards: selectCards(state), rows: state.tasks.data, now: pageNow };
  const running = own.rows.filter((row) => row.status === 'active' && row.active_since !== null);
  return { cards: own.cards, running, now: own.now, stands: own.now < clock };
}
