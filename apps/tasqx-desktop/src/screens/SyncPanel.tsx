import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';

import { useConnection } from '../api';
import type { SyncError, SyncStatus } from '../api/sync';
import { useRoute } from '../shell/router';
import { toSolve, useSync, useSyncAsked, useSyncPress, type Sync } from '../state/sync';
import { useNow } from '../state/useNow';
import { CheckField } from '../ui/CheckField';
import { Button } from '../ui/primitives';
import { SyncNumbers } from './SyncNumbers';
import { endedWords, helpWords, placeWords, runningWords, said, triesWords, when } from './syncWords';

/** No event tells of the end of a sync in another program. */
const ASK_WHILE_ELSEWHERE_MS = 2_000;
/** Nor of a setup or a setting there. */
const ASK_MS = 10_000;

/** Settings › Sync (D379, D380). The last part of the page: what it says of a sync moves nothing under it. */
export function SyncPanel() {
  const heading = useRef<HTMLHeadingElement>(null);
  const { at } = useRoute().query;
  // The notice on another screen leads here.
  useEffect(() => {
    if (at !== 'sync') return;
    heading.current?.focus({ preventScroll: true });
    heading.current?.scrollIntoView?.({ block: 'start' });
  }, [at]);
  return (
    <section className="screen-section" aria-labelledby="settings-sync">
      <h2 id="settings-sync" ref={heading} tabIndex={-1}>
        Sync
      </h2>
      <SyncBody />
    </section>
  );
}

const elsewhere = (sync: Sync | undefined): boolean => sync !== undefined && sync !== 'none' && sync.running?.by === 'elsewhere';

function SyncBody() {
  const live = useConnection().state.status === 'live';
  const { data, error } = useSync();
  useSyncAsked(live ? (elsewhere(data) ? ASK_WHILE_ELSEWHERE_MS : ASK_MS) : null);
  if (error !== null && live) return <CannotTell error={error} />;
  if (data === undefined) return <p className="muted">{live ? 'Asking the daemon how sync stands.' : 'The daemon does not answer, so how sync stands is not known.'}</p>;
  if (data === 'none') return <TooOld />;
  return data.set_up ? <Standing sync={data} live={live} /> : <NotSetUp />;
}

function CannotTell({ error }: { error: SyncError }) {
  return (
    <Solve lead="tasqx cannot read how sync stands. No sync runs until this is solved." error={error}>
      This page looks again automatically.
    </Solve>
  );
}

function TooOld() {
  return (
    <p>
      The tasqx daemon that runs now is too old for this. Update tasqx, and then start <code>tasqx daemon</code> again.
    </p>
  );
}

function NotSetUp() {
  return (
    <div className="sync">
      <p>Sync is not set up. With sync, your computers have the same tasks. They share a copy in a folder or a bucket of your own.</p>
      <p>
        To set it up, run <code>tasqx sync setup</code> in a terminal. It asks you what it needs. After that you see here how sync stands.
      </p>
    </div>
  );
}

function Row({ label, title, children }: { label: string; title?: string; children: ReactNode }) {
  return (
    <div className="sync-row">
      <dt>{label}</dt>
      <dd title={title}>{children}</dd>
    </div>
  );
}

function Standing({ sync, live }: { sync: SyncStatus; live: boolean }) {
  const now = useNow(10_000);
  const { relative, absolute } = when(sync.synced_at, now);
  const start = useSyncPress('sync.start');
  const solve = toSolve({ data: sync, fresh: true, error: null, goodAt: null });
  // An automatic one gives way, so it holds up nobody.
  const runs = start.busy || (sync.running !== null && sync.running.by !== 'automatic');
  return (
    <div className="sync">
      <dl className="sync-facts">
        <Row label="Shared copy">
          <span className={sync.place === null ? undefined : 'mono'}>{placeWords(sync.place, sync.connector)}</span>
        </Row>
        <Row label="Last synced" title={absolute}>
          {sync.synced_at === null ? 'Not yet' : relative}
        </Row>
        <Row label="Encrypted">{sync.encrypted ? 'Yes, only who has the sync passphrase can read the copy' : 'No, this computer has no sync passphrase'}</Row>
      </dl>
      <div className="sync-now">
        <Button variant="primary" disabled={!live} aria-disabled={runs || undefined} aria-busy={runs || undefined} onClick={() => !runs && start.press()}>
          Sync now
        </Button>
        <p role="status">{nowWords(sync, start.busy, solve !== null, now)}</p>
      </div>
      <Trouble sync={sync} solve={solve} refused={start.error} now={now} />
      <SyncNumbers sync={sync} now={now} />
      <Automatic sync={sync} live={live} />
    </div>
  );
}

/** The one line that is always there, so that nothing under it moves when a sync begins. */
function nowWords({ running, last }: SyncStatus, starts: boolean, waits: boolean, now: number): string {
  if (running !== null) return runningWords(running);
  if (starts) return runningWords({ by: 'request', since: null });
  // What went well before would speak against the problem under it.
  if (waits) return '';
  return last === null ? 'No sync is running.' : endedWords(last, when(last.at, now).relative);
}

/** What is wrong, once, and whose turn it is. */
function Trouble({ sync, solve, refused, now }: { sync: SyncStatus; solve: SyncError | null; refused: SyncError | null; now: number }) {
  const { failed, on } = sync.automatic;
  if (solve !== null) {
    return (
      <Solve lead="Sync waits for you. Nothing is sent or merged until this is solved:" error={solve}>
        {helpWords(solve)} Then press Sync now.
      </Solve>
    );
  }
  if (on && failed !== undefined) {
    return (
      <div className="sync-note">
        <p>{triesWords(failed, when(failed.since, now).relative)}</p>
        <Said text={failed.message} />
      </div>
    );
  }
  const error = refused ?? sync.last?.error;
  if (error == null) return null;
  return (
    <div className="sync-note">
      <p>What you change stays on this computer until a sync works. Press Sync now to try again. This is why it stopped:</p>
      <Said text={error.message} />
    </div>
  );
}

function Solve({ lead, error, children }: { lead: string; error: SyncError; children: ReactNode }) {
  return (
    <div className="edit-notice" role="alert">
      <p>{lead}</p>
      <Said text={error.message} />
      <p>{children}</p>
    </div>
  );
}

/** The daemon's own words, which name the command that helps. */
const Said = ({ text }: { text: string }) => <p className="sync-said">{said(text)}</p>;

/** The daemon says after each press what holds, and that is what the box shows. */
function Automatic({ sync: { automatic }, live }: { sync: SyncStatus; live: boolean }) {
  const { client } = useConnection();
  const { busy, error, press } = useSyncPress('sync.automatic');
  if (client.capabilities !== null && !client.supports('sync.automatic')) return <AutomaticInWords on={automatic.on} />;
  return (
    <CheckField
      label="Sync automatically"
      hint="Sends your changes after a few seconds, and looks for changes from your other computers every 5 minutes. It downloads the whole shared copy each time, so leave it off on a connection you pay for by use. This holds for every task file on this computer."
      error={error === null ? undefined : `This did not change. ${said(error.message)}`}
      checked={automatic.on}
      disabled={!live}
      aria-disabled={busy || undefined}
      onChange={(event) => press({ on: event.target.checked })}
    />
  );
}

function AutomaticInWords({ on }: { on: boolean }) {
  return (
    <p>
      Automatic sync is {on ? 'on' : 'off'}. To turn it {on ? 'off' : 'on'}, run <code>{`tasqx config set sync.automatic ${String(!on)}`}</code> in a terminal.
    </p>
  );
}
