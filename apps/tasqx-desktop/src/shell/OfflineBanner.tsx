import { UI_LOCALE } from '../state/relative';
import { Button } from '../ui/primitives';

/**
 * What is wrong and what to do about it, under the retry line (D303). No
 * daemon on the address is the common case and gets the command that starts
 * one on exactly that address (a bare `tasqx daemon` follows the terminal's
 * TASQX_SOCK); anything else shows its reason and where the app's address is
 * shown.
 */
function Explanation({ noDaemonAt, diagnostic }: { noDaemonAt: string | null; diagnostic: string | null }) {
  if (noDaemonAt !== null) {
    return (
      <p className="offline-banner-detail">
        No tasqx daemon is running at <span className="mono">{noDaemonAt}</span>. Start one on that address in a
        terminal with <code>{`tasqx daemon --socket ${noDaemonAt}`}</code>; the app connects as soon as it is up.
      </p>
    );
  }
  if (diagnostic === null) return null;
  return (
    <p className="offline-banner-detail">
      Cannot reach the tasqx daemon: <span className="mono">{diagnostic}</span>. Settings › Connection shows the
      address the app uses; it has to match the one <code>tasqx daemon</code> listens on.
    </p>
  );
}

/**
 * Shown above the centre region while the client is not live. The time comes
 * from the client's retry schedule, so it is rendered, never computed here.
 */
export function OfflineBanner({
  nextRetryAt,
  attempt,
  noDaemonAt,
  diagnostic,
  onStop,
  onRetryNow,
}: {
  nextRetryAt: number | null;
  attempt: number;
  noDaemonAt: string | null;
  diagnostic: string | null;
  onStop: () => void;
  onRetryNow: () => void;
}) {
  const when =
    nextRetryAt === null
      ? attempt === 0
        ? 'connecting'
        : 'not retrying'
      : `retrying at ${new Date(nextRetryAt).toLocaleTimeString(UI_LOCALE)}`;
  return (
    <div className="offline-banner" role="alert">
      <div className="offline-banner-row">
        <span className="offline-banner-text">{`Offline — ${when} (attempt ${attempt})`}</span>
        <Button size="sm" onClick={onStop}>
          Stop
        </Button>
        <Button size="sm" variant="primary" onClick={onRetryNow}>
          Retry now
        </Button>
      </div>
      <Explanation noDaemonAt={noDaemonAt} diagnostic={diagnostic} />
    </div>
  );
}
