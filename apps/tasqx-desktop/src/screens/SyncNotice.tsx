import { formatRoute, useRoute } from '../shell/router';
import { useSyncAsked, useSyncKept, toSolve } from '../state/sync';

/** A person can solve it in a terminal, of which no event tells. */
const ASK_MS = 30_000;

/** On every screen but Settings, and only when a sync waits for a person. A failure that is tried again shows in Settings alone. */
export function SyncNotice() {
  const sync = useSyncKept();
  const { screen } = useRoute();
  const waits = toSolve(sync) !== null && screen !== 'settings';
  useSyncAsked(waits ? ASK_MS : null);
  if (!waits) return null;
  return (
    <div className="update-notice" role="status">
      <span className="update-notice-text">Sync has stopped and waits for you.</span>
      <a href={formatRoute({ screen: 'settings', query: { at: 'sync' } })}>See what to do</a>
    </div>
  );
}
