import { calendarDay, clock } from '../state/due';
import { useNow } from '../state/useNow';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';
import { offlineWords } from './ConnectionNews';

/**
 * The connection's four non-live states, as the design names them (D307), each
 * of the screen in view (#127):
 *
 * - `warm`: the screen loaded before the daemon went away; its copy stays at
 *   full contrast, reads work, writes are paused.
 * - `cold`: it loaded nothing since the app opened, so there is no copy: no
 *   data and no zeros, only what to do. Stopping its retries leaves it cold:
 *   there is still no copy to show.
 * - `reconnecting`: the daemon answered and the app is catching up; still
 *   read-only.
 * - `stopped`: the retries were stopped over a copy; nothing retries until
 *   asked.
 */
export type OfflineKind = 'warm' | 'cold' | 'reconnecting' | 'stopped';

export function offlineKind(state: { offline: boolean; stopped: boolean; status: string }, hasCopy: boolean): OfflineKind | null {
  if (!state.offline) return null;
  // Whether there is a copy does not depend on retrying (D307).
  if (!hasCopy) return 'cold';
  if (state.stopped) return 'stopped';
  return state.status === 'synchronizing' ? 'reconnecting' : 'warm';
}

/**
 * What is wrong and what to do about it, under the notice (D303). No daemon on
 * the address is the common case and gets the command that starts one on
 * exactly that address (a bare `tasqx daemon` follows the terminal's
 * TASQX_SOCK); anything else shows its reason and where the app's address is
 * shown.
 */
function Explanation({ noDaemonAt, diagnostic }: { noDaemonAt: string | null; diagnostic: string | null }) {
  if (noDaemonAt !== null) {
    return (
      <p className="notice-detail">
        No tasqx daemon is running at <span className="mono">{noDaemonAt}</span>. Start one on that address in a
        terminal with <code>{`tasqx daemon --socket ${noDaemonAt}`}</code>; the app connects as soon as it is up.
      </p>
    );
  }
  if (diagnostic === null) return null;
  return (
    <p className="notice-detail">
      Cannot reach the tasqx daemon: <span className="mono">{diagnostic}</span>. Settings › Connection shows the
      address the app uses; it has to match the one <code>tasqx daemon</code> listens on.
    </p>
  );
}

/** The seconds to the next try; a countdown is decoration, so it is hidden from a screen reader. */
function Countdown({ at }: { at: number | null }) {
  const now = useNow(1000);
  if (at === null) return null;
  const seconds = Math.max(0, Math.ceil((at - now) / 1000));
  return (
    <span className="notice-countdown mono" aria-hidden="true">
      Next try in {seconds} s.
    </span>
  );
}

/** Under the cold state's buttons, one fact to a line; while a try is out its line stays, so the others do not jump. */
function ColdMeta({ stopped, nextRetryAt, attempt }: Pick<Props, 'stopped' | 'nextRetryAt' | 'attempt'>) {
  return (
    <div className="cold-meta mono">
      {!stopped && (
        <>
          <p aria-hidden="true">{nextRetryAt === null ? 'Trying now.' : <Countdown at={nextRetryAt} />}</p>
          <p>Attempt {attempt}.</p>
        </>
      )}
      <p>Appearance and Updates in Settings work offline.</p>
    </div>
  );
}

type Props = {
  kind: OfflineKind;
  /** When the oldest of what this screen shows was read; null where it shows nothing it read. */
  snapshotAt: number | null;
  offlineSince: number | null;
  nextRetryAt: number | null;
  attempt: number;
  noDaemonAt: string | null;
  diagnostic: string | null;
  /** The retries were stopped; only the cold state words it differently. */
  stopped: boolean;
  onStop: () => void;
  onRetryNow: () => void;
  /** Where the cold state sends a user who wants to check the address. */
  connectionHref: string;
};

/** `snapshot 13:58`, with the day once that is not today. */
function Snapshot({ at }: { at: number }) {
  const now = useNow(30_000);
  const day = new Date(at).toDateString() === new Date(now).toDateString() ? '' : `${calendarDay(at, now)} `;
  return <span className="notice-snapshot mono">{`snapshot ${day}${clock(at)}`}</span>;
}

function Retry({ label, onRetryNow }: { label: string; onRetryNow: () => void }) {
  return (
    <Button size="sm" onClick={onRetryNow} aria-keyshortcuts="r">
      <Icon name="refresh" />
      {label}
      <Kbd keys="r" />
    </Button>
  );
}

function Stop({ onStop }: { onStop: () => void }) {
  return (
    <Button size="sm" variant="ghost" onClick={onStop}>
      Stop
    </Button>
  );
}

/** This screen has read nothing since the app opened: what to do, and no data. */
function ColdState({ noDaemonAt, diagnostic, stopped, onStop, onRetryNow, connectionHref, nextRetryAt, attempt }: Props) {
  return (
    <section className="cold-state" role="region" aria-label="Offline">
      <div className="cold-mark" aria-hidden="true">
        <Icon name="offline" />
      </div>
      <h2>Can’t reach the daemon yet</h2>
      <p>
        This screen has not loaded anything since the app opened, so there is no earlier copy to show.{' '}
        {stopped
          ? 'Offline, not retrying: nothing retries until you ask.'
          : 'It fills in the moment the daemon answers; nothing here is a zero.'}
      </p>
      <Explanation noDaemonAt={noDaemonAt} diagnostic={diagnostic} />
      <div className="cold-actions">
        <Retry label={stopped ? 'Try again' : 'Retry now'} onRetryNow={onRetryNow} />
        <a className="btn btn-secondary btn-sm" href={connectionHref}>
          Connection settings
        </a>
        {!stopped && <Stop onStop={onStop} />}
      </div>
      <ColdMeta stopped={stopped} nextRetryAt={nextRetryAt} attempt={attempt} />
    </section>
  );
}

function CatchingUp({ snapshotAt }: Props) {
  return (
    <p>
      <strong>Back online, catching up.</strong> Reading what changed while the daemon was away.{' '}
      {snapshotAt !== null && (
        <>
          The list below is still the earlier copy, <Snapshot at={snapshotAt} />.{' '}
        </>
      )}
      Changes unlock when this finishes.
    </p>
  );
}

function Away({ kind, snapshotAt, offlineSince, nextRetryAt }: Props) {
  const stopped = kind === 'stopped';
  return (
    <p>
      <strong>{stopped ? 'Offline, not retrying.' : offlineWords(offlineSince)}</strong>{' '}
      {snapshotAt !== null && (
        <>
          Showing what this screen last read, <Snapshot at={snapshotAt} />.{' '}
        </>
      )}
      {stopped ? 'Nothing retries until you ask; changes are paused.' : 'You can read what is here; changes are paused, and new filters wait, until the daemon answers.'}{' '}
      {!stopped && <Countdown at={nextRetryAt} />}
    </p>
  );
}

/**
 * Shown at the top of the content while the client is not live. What it says
 * of the copy is of the screen under it (#127); what is announced of all this
 * is `ConnectionNews`'s, so nothing here is a live region.
 */
export function OfflineBanner(props: Props) {
  const { kind, noDaemonAt, diagnostic, onStop, onRetryNow } = props;
  if (kind === 'cold') return <ColdState {...props} />;
  const back = kind === 'reconnecting';
  return (
    <section className="notice" data-kind={kind} role="region" aria-label={back ? 'Reconnecting' : 'Offline'}>
      <span className="notice-icon" aria-hidden="true">
        <Icon name={back ? 'refresh' : 'offline'} />
      </span>
      <div className="notice-text">
        {back ? <CatchingUp {...props} /> : <Away {...props} />}
        {!back && <Explanation noDaemonAt={noDaemonAt} diagnostic={diagnostic} />}
      </div>
      {!back && (
        <div className="notice-actions">
          <Retry label={kind === 'stopped' ? 'Try again' : 'Retry now'} onRetryNow={onRetryNow} />
          {kind === 'warm' && <Stop onStop={onStop} />}
        </div>
      )}
    </section>
  );
}
