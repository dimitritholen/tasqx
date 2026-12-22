import type { ReactNode } from 'react';

import { clock } from '../state/due';
import { useNow } from '../state/useNow';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';

/**
 * The connection's four non-live states, as the design names them (D307):
 *
 * - `warm`: the window loaded before the daemon went away; its copy stays on
 *   screen at full contrast, reads work, writes are paused.
 * - `cold`: nothing loaded since the window opened, so there is no copy:
 *   no data and no zeros, only what to do. Stopping its retries leaves it
 *   cold: there is still no copy to show.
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

/** The seconds to the next try; a countdown is decoration, so it is hidden from the live region. */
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

/** A dashed chip naming the tasqx task that will supply what is missing here. */
export function PlannedGap({ task, what }: { task: number; what: string }) {
  return (
    <span className="planned-gap" title={`Planned: ${what} (tasqx task #${task})`}>
      planned · #{task}
    </span>
  );
}

type Props = {
  kind: OfflineKind;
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

/**
 * Shown at the top of the content while the client is not live. Times come
 * from the connection (offline since, next try); the time of the copy on
 * screen waits for the query layer to record one (#127), so it is marked, not
 * made up.
 */
export function OfflineBanner(props: Props) {
  const { kind, offlineSince, nextRetryAt, attempt, noDaemonAt, diagnostic, stopped, onStop, onRetryNow, connectionHref } = props;
  const since = offlineSince === null ? 'Offline.' : `Offline since ${clock(offlineSince)}.`;

  const retry = (label: string) => (
    <Button size="sm" onClick={onRetryNow} aria-keyshortcuts="r">
      <Icon name="refresh" />
      {label}
      <Kbd keys="r" />
    </Button>
  );

  // One polite message per state, never the countdown.
  const spoken: Record<OfflineKind, string> = {
    warm: `${since} Showing the last copy this window loaded. Changes are paused. Retrying automatically.`,
    cold: stopped
      ? 'Offline, not retrying. Nothing loaded in this window yet. Press r to try again.'
      : 'Offline. Nothing loaded in this window yet. Retrying automatically.',
    reconnecting: 'Reconnected. Synchronising.',
    stopped: 'Offline, not retrying. Press r to try again.',
  };

  let body: ReactNode;
  let actions: ReactNode;
  if (kind === 'cold') {
    return (
      <section className="cold-state" role="region" aria-label="Offline">
        <span className="sr-only" role="status">
          {spoken.cold}
        </span>
        <div className="cold-mark" aria-hidden="true">
          <Icon name="offline" />
        </div>
        <h2>Can’t reach the daemon yet</h2>
        <p>
          This window has not loaded anything since it opened, so there is no earlier copy to show.{' '}
          {stopped
            ? 'Offline, not retrying: nothing retries until you ask.'
            : 'It fills in the moment the daemon answers; nothing here is a zero.'}
        </p>
        <Explanation noDaemonAt={noDaemonAt} diagnostic={diagnostic} />
        <div className="cold-actions">
          {retry(stopped ? 'Try again' : 'Retry now')}
          <a className="btn btn-secondary btn-md" href={connectionHref}>
            Connection settings
          </a>
          {!stopped && (
            <Button size="sm" variant="ghost" onClick={onStop}>
              Stop
            </Button>
          )}
        </div>
        <ColdMeta stopped={stopped} nextRetryAt={nextRetryAt} attempt={attempt} />
      </section>
    );
  }
  if (kind === 'reconnecting') {
    body = (
      <>
        <strong>Back online, catching up.</strong> Reading what changed while the daemon was away. The list below is
        still the earlier copy; changes unlock when this finishes.
      </>
    );
  } else if (kind === 'stopped') {
    body = (
      <>
        <strong>Offline, not retrying.</strong> Nothing retries until you ask. Showing the last copy this window
        loaded <PlannedGap task={127} what="the time of the copy" />.
      </>
    );
    actions = retry('Try again');
  } else {
    body = (
      <>
        <strong>{since}</strong> Showing the last copy this window loaded <PlannedGap task={127} what="the time of the copy" />.
        Read and filter freely; changes are paused until the daemon answers. <Countdown at={nextRetryAt} />
      </>
    );
    actions = (
      <>
        {retry('Retry now')}
        <Button size="sm" variant="ghost" onClick={onStop}>
          Stop
        </Button>
      </>
    );
  }

  return (
    <section
      className="notice"
      data-kind={kind}
      role="region"
      aria-label={kind === 'reconnecting' ? 'Reconnecting' : 'Offline'}
    >
      <span className="sr-only" role="status">
        {spoken[kind]}
      </span>
      <span className="notice-icon" aria-hidden="true">
        <Icon name={kind === 'reconnecting' ? 'refresh' : 'offline'} />
      </span>
      <div className="notice-text">
        <p>{body}</p>
        {kind !== 'reconnecting' && <Explanation noDaemonAt={noDaemonAt} diagnostic={diagnostic} />}
      </div>
      {actions && <div className="notice-actions">{actions}</div>}
    </section>
  );
}
