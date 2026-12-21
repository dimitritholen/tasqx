import { useRoute } from '../shell/router';
import type { DashSet } from './panels';
import { selectCards, useStore } from './store';
import type { Cards } from './store';
import { useHeld } from './useLiveRead';

/** The slot the dashboard's set is held in. */
export const DASH = 'dash';

/**
 * The counts round and on the screen. On the dashboard they are those of the
 * set it is drawn from, so the header, the sidebar, the tiles, the queue and
 * the charts change together (D328); elsewhere they are the summary's.
 */
export function useCards(): Cards {
  const { state } = useStore();
  const { screen } = useRoute();
  const { data: set } = useHeld<DashSet>(DASH);
  return (screen === 'dashboard' ? set?.cards : null) ?? selectCards(state);
}
