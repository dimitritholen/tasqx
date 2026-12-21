import { useMemo } from 'react';

import { useRoute } from '../shell/router';
import { countCards } from './panels';
import type { DashSet } from './panels';
import { selectCards, useStore } from './store';
import type { Cards } from './store';
import { useHeld } from './useLiveRead';

/** The key the dashboard's set is held under. */
export const DASH = 'dash';

/**
 * The set the dashboard counts from, or undefined when there is none to count
 * from. One left over from an earlier visit counts only while it agrees with
 * the summary, which followed the daemon in the meantime (D328).
 */
export function useDashSet(): DashSet | undefined {
  const { state } = useStore();
  const { data: set, left } = useHeld<DashSet>(DASH);
  const { summary } = state;
  return useMemo(() => {
    if (set === undefined || left !== true || summary.data.report === null || set.cut) return set;
    const known = selectCards({ summary });
    return Object.entries(countCards(set)).every(([id, count]) => known[id as keyof Cards] === count) ? set : undefined;
  }, [left, set, summary]);
}

/**
 * The counts round and on the screen. On the dashboard they are those of the
 * set its panels are drawn from, so the header, the sidebar, the tiles and the
 * charts change together (D328); elsewhere they are the summary's.
 */
export function useCards(): Cards {
  const { state } = useStore();
  const { screen } = useRoute();
  const set = useDashSet();
  const own = useMemo(() => (screen !== 'dashboard' || set === undefined || set.cut ? null : countCards(set)), [screen, set]);
  return { ...selectCards(state), ...own };
}
