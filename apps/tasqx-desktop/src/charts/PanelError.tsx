import { useState } from 'react';

import type { ApiError } from '../api/envelope';
import { Icon } from '../ui/icons';
import { Button } from '../ui/primitives';

/** A panel whose read failed with nothing to show instead: what was asked, the daemon's words, and what to do. */
export function PanelError({ title, asked, error, onRetry }: { title: string; asked: string; error: ApiError; onRetry: () => void }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  const details = `${asked} → ${error.code}: ${error.message}`;
  return (
    <div className="panel-error" role="alert">
      <h3>
        <Icon name="alert" />
        {title}
      </h3>
      <p className="panel-error-said">
        {asked} → <b>{error.code}</b>: {error.message}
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
export function StaleNote({ error, from, onRetry }: { error: ApiError | null; /** When what is shown was read. */ from?: string; onRetry: () => void }) {
  if (error === null) return null;
  return (
    <p className="stale-note" role="status">
      <Icon name="alert" />
      <span title={error.message}>
        Could not refresh: {error.code}
        {from !== undefined && `. Shown as it was at ${from}`}
      </span>
      <button type="button" className="link-btn" onClick={onRetry}>
        Try again
      </button>
    </p>
  );
}
