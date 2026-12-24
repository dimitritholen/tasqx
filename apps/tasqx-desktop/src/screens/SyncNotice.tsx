import { formatRoute, useRoute } from '../shell/router';
import { stoppedBy, toSolve, useSyncAsked, useSyncKept, type Sync } from '../state/sync';

/** A person can solve it in a terminal, of which no event tells. */
const ASK_MS = 30_000;

/** A sync in a terminal can stop on what was wrong before it. */
const mayStopAgain = (sync: Sync | undefined): boolean => sync !== undefined && sync !== 'none' && sync.running?.by === 'elsewhere' && stoppedBy(sync) !== null;

/** On every screen but Settings, and only when a sync waits for a person or nobody can tell. A failure that is tried again shows in Settings alone. */
export function SyncNotice() {
  const sync = useSyncKept();
  const { screen } = useRoute();
  const elsewhere = screen !== 'settings';
  const waits = toSolve(sync) !== null && elsewhere;
  useSyncAsked(waits || (elsewhere && mayStopAgain(sync.data)) ? ASK_MS : null);
  if (!waits) return null;
  const unknown = sync.error !== null;
  return (
    <div className="update-notice" role="status">
      <span className="update-notice-text">{unknown ? 'It is not known how sync stands.' : 'Sync has stopped and waits for you.'}</span>
      <a href={formatRoute({ screen: 'settings', query: { at: 'sync' } })}>{unknown ? 'See why' : 'See what to do'}</a>
    </div>
  );
}
