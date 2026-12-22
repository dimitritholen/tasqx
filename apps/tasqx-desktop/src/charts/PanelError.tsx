import { useState } from 'react';

import { useConnection } from '../api';
import type { ApiError } from '../api/envelope';
import { clock } from '../state/due';
import type { LiveRead } from '../state/useLiveRead';
import { Icon } from '../ui/icons';
import { Button } from '../ui/primitives';

/** A panel whose read failed with nothing to show instead: what was asked, the daemon's words, and what to do. */
export function PanelError({ title, error, onRetry }: { title: string; error: ApiError; onRetry: () => void }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  const asked = error.asked === undefined ? '' : `${error.asked} → `;
  const details = `${asked}${error.code}: ${error.message}`;
  return (
    <div className="panel-error" role="alert">
      <h3>
        <Icon name="alert" />
        {title}
      </h3>
      <p className="panel-error-said">
        {asked}
        <b>{error.code}</b>: {error.message}
      </p>
      <div className="panel-error-actions">
        <Button variant="primary" onClick={onRetry}>
          Try again
        </Button>
        <Button
          onClick={() => {
            void (async () => {
              try {
                await navigator.clipboard.writeText(details);
                setCopied(true);
              } catch {
                setCopied(false);
              }
            })();
          }}
        >
          {copied === null ? 'Copy details' : copied ? 'Copied' : 'Could not copy'}
        </Button>
      </div>
    </div>
  );
}

/** What is shown is the last good answer, and a newer one could not be read. */
export function StaleNote({ error, at, onRetry }: { error: ApiError | null; /** When what is shown was read. */ at: number; onRetry: () => void }) {
  if (error === null) return null;
  return (
    <p className="stale-note" role="status">
      <Icon name="alert" />
      <span title={error.message}>
        Could not refresh: {error.code}. Shown as it was at {clock(at)}
      </span>
      <button type="button" className="link-btn" onClick={onRetry}>
        Try again
      </button>
    </p>
  );
}

/** Over a list or a table that is read again in place: nothing while that goes well, so it never moves for it. */
export function ReadAge({ read }: { read: LiveRead<{ at: number }> }) {
  const live = useConnection().state.status === 'live';
  if (read.data === undefined || (live && read.error === null)) return null;
  return <SetAge read={read} at={read.data.at} />;
}

/** Beside a set that is not the daemon's last word: when it was read, and whether a newer one failed or is on its way (D328). */
export function SetAge({ read, at }: { read: LiveRead<unknown>; at: number }) {
  const { status } = useConnection().state;
  if (read.error !== null) return <StaleNote error={read.error} at={at} onRetry={read.retry} />;
  if (read.fresh) return null;
  return (
    <p className="as-of">
      as of {clock(at)}
      {status === 'live' && ' · reading again'}
    </p>
  );
}
