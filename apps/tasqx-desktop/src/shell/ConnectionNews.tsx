import { useState } from 'react';

import type { ConnectionState } from '../api/connection';
import { clock } from '../state/due';

/** `Offline since 14:05.`, or without the time where none is known. */
export const offlineWords = (since: number | null): string => (since === null ? 'Offline.' : `Offline since ${clock(since)}.`);

/**
 * The one place that tells a screen reader about the connection (#127). It is
 * always there, so a change of its text is announced, and the text changes
 * only when the outage begins, is stopped or is over: not for a try, a second
 * of the countdown or another screen, which the notice shows for the eye.
 */
export function ConnectionNews({ state }: { state: Pick<ConnectionState, 'offline' | 'offlineSince' | 'stopped'> }) {
  const [wasOffline, setWasOffline] = useState(false);
  if (state.offline && !wasOffline) setWasOffline(true);
  const line = () => {
    if (!state.offline) return wasOffline ? 'Back online. Changes can be saved again.' : '';
    if (state.stopped) return 'Offline, not retrying. Press r to try again.';
    return `${offlineWords(state.offlineSince)} Changes are paused. Retrying automatically.`;
  };
  return (
    <div className="sr-only" role="status" data-testid="connection-news">
      {line()}
    </div>
  );
}
