import { act, screen, waitFor, within } from '@testing-library/react';

import type { SyncStatus } from '../api/sync';
import { baselineScript, live, settle, type Harness } from '../test/harness';
import { fails, taskList, taskRow, type Script } from '../test/scripted';
import { AT, did, syncDaemon, syncStatus } from '../test/sync';

const open = async (script: Script, hash = '#/settings'): Promise<Harness> => {
  const it = await live(baselineScript(taskList([taskRow({ short_id: 1 })]), script), hash);
  await settle();
  return it;
};
const panel = () => within(screen.getByRole('region', { name: 'Sync' }));
const now = () => panel().getByRole('button', { name: 'Sync now' });
const box = () => panel().getByRole('checkbox', { name: 'Sync automatically' });
const WAITS = 'Sync has stopped and waits for you.';
const LOST = fails('transport_unavailable', 'transport unavailable: did not answer in 30 s');

async function told({ transport }: Harness, daemon: { now: SyncStatus }, change: Partial<SyncStatus>): Promise<void> {
  daemon.now = { ...daemon.now, ...change };
  await act(async () => {
    transport.pushSync({ running: daemon.now.running, last: daemon.now.last });
    await Promise.resolve();
  });
  await settle();
}

const later = () => new Date(Date.now() + 1000).toISOString();
const problem = { code: 'bad_request', message: 'sync: this store has no passphrase' };
const refused = { last: { at: AT, by: 'request', ok: false, error: problem } } as const;
const runs = { by: 'request', since: AT } as const;
const automatic = { on: true, failed: { at: AT, since: AT, tries: 2, message: problem.message, for_a_person: true } };

/** Whatever it was that a person had to solve: the sync that runs shows if it is. */
const OLDER = { 'a problem': { problem }, 'an automatic sync that waits': { automatic }, 'a sync that was refused': refused };

describe('an older failure while a sync runs', () => {
  it.each(Object.entries(OLDER))('waits for nobody in Settings, and does when it stops again: %s', async (_, older) => {
    const daemon = syncDaemon(syncStatus(older));
    const it = await open(daemon.script);
    expect(panel().getByRole('alert')).toHaveTextContent('Sync waits for you.');
    await told(it, daemon, { running: runs });
    expect(panel().queryByRole('alert')).toBeNull();
    expect(panel().queryByText(/waits for you/)).toBeNull();
    // It keeps its place, so that nothing under it moves.
    expect(panel().getByText('This store has no passphrase').closest('.edit-notice')).toHaveTextContent('The sync that runs now shows if it is solved.');
    expect(panel().getByRole('status')).toHaveTextContent('Syncing.');
    await told(it, daemon, { running: null });
    expect(panel().getByRole('alert')).toHaveTextContent('Sync waits for you.');
  });

  it('is not told on another screen until the sync stops again', async () => {
    const daemon = syncDaemon(syncStatus(refused));
    const it = await open(daemon.script, '#/tasks');
    expect(screen.getByText(WAITS)).toBeInTheDocument();
    await told(it, daemon, { running: runs });
    expect(screen.queryByText(WAITS)).toBeNull();
    await told(it, daemon, { running: null });
    expect(screen.getByText(WAITS)).toBeInTheDocument();
  });

  it('is told again after a sync in a terminal, of whose end no event tells', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const daemon = syncDaemon(syncStatus({ ...refused, running: { by: 'elsewhere', since: null } }));
      await open(daemon.script, '#/tasks');
      expect(screen.queryByText(WAITS)).toBeNull();
      daemon.now = { ...daemon.now, running: null };
      await act(() => vi.advanceTimersByTimeAsync(31_000));
      expect(screen.getByText(WAITS)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not ask to press Sync now while one runs', async () => {
    const error = { code: 'internal', message: 'sync: the folder is gone' };
    await open(syncDaemon(syncStatus({ last: { at: AT, by: 'request', ok: false, error }, running: runs })).script);
    expect(panel().getByText('The folder is gone')).toBeInTheDocument();
    expect(panel().queryByText(/Press Sync now/)).toBeNull();
  });
});

describe('a status that cannot be read', () => {
  const script = { ...syncDaemon(syncStatus()).script, 'sync.status': fails('internal', 'sync: tasks.db.sync.json is not a valid sync state') };

  it('says that it is not known how sync stands, and not that it has stopped', async () => {
    const it = await open(script, '#/tasks');
    expect(screen.queryByText(WAITS)).toBeNull();
    expect(screen.getByText('It is not known how sync stands.')).toBeInTheDocument();
    await it.user.click(screen.getByRole('link', { name: 'See why' }));
    await waitFor(() => expect(panel().getByRole('alert')).toHaveTextContent('it is not known if sync works'));
    expect(panel().getByRole('alert')).not.toHaveTextContent('No sync runs');
  });
});

describe('Sync now that did not go well', () => {
  it('is no refusal when the answer got lost, and goes once a sync is seen to run', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open({ ...daemon.script, 'sync.start': LOST });
    await it.user.click(now());
    expect(await panel().findByText(/No answer came, so it is not known if a sync began/)).toBeInTheDocument();
    expect(panel().queryByText(/This is why it stopped/)).toBeNull();
    expect(panel().queryByText(/did not answer in 30 s/)).toBeNull();
    await told(it, daemon, { running: runs });
    expect(panel().queryByText(/No answer came/)).toBeNull();
    // Nor does it come back.
    await told(it, daemon, { running: null });
    expect(panel().queryByText(/No answer came/)).toBeNull();
  });

  it.each([
    ['this daemon', () => ({ last: { at: later(), by: 'automatic', ok: true, result: did() } }) as const],
    ['a terminal', () => ({ synced_at: later() })],
  ])('goes away after a sync by %s that worked', async (_, worked) => {
    const daemon = syncDaemon(syncStatus());
    const it = await open({ ...daemon.script, 'sync.start': fails('conflict', 'sync: the daemon stops, so none starts') });
    await it.user.click(now());
    expect(await panel().findByText('The daemon stops, so none starts')).toBeInTheDocument();
    // What was so before the press proves nothing.
    await told(it, daemon, { last: { at: AT, by: 'automatic', ok: true, result: did() } });
    expect(panel().getByText('The daemon stops, so none starts')).toBeInTheDocument();
    await told(it, daemon, worked());
    expect(panel().queryByText('The daemon stops, so none starts')).toBeNull();
  });
});

describe('the switch that did not go well', () => {
  it('is no refusal when the answer got lost, and is silent once it is seen to have changed', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open({ ...daemon.script, 'sync.automatic': LOST });
    await it.user.click(box());
    expect(await panel().findByText(/^No answer came, so this may not have changed/)).toBeInTheDocument();
    expect(panel().queryByText(/This did not change/)).toBeNull();
    await told(it, daemon, { automatic: { on: true } });
    expect(box()).toBeChecked();
    expect(box()).toBeValid();
    expect(panel().queryByText(/No answer came/)).toBeNull();
  });

  it('says nothing when it changed although the answer got lost', async () => {
    const daemon = syncDaemon(syncStatus());
    const lost = () => {
      daemon.now = { ...daemon.now, automatic: { on: true } };
      return LOST;
    };
    const it = await open({ ...daemon.script, 'sync.automatic': lost });
    await it.user.click(box());
    await waitFor(() => expect(box()).toBeChecked());
    await settle();
    expect(box()).toBeValid();
  });
});

describe('an error that comes later is read out', () => {
  it('of the switch', async () => {
    const it = await open({ ...syncDaemon(syncStatus()).script, 'sync.automatic': fails('bad_request', 'config.toml is not valid TOML') });
    await it.user.click(box());
    expect(await panel().findByRole('alert')).toHaveTextContent('This did not change. config.toml is not valid TOML');
  });

  it('of a sync, in a place that is there before it, and without the time that runs on', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open(daemon.script);
    const spoken = () => screen.getByRole('region', { name: 'Sync' }).querySelector('[aria-live="polite"]');
    const before = spoken();
    expect(before).toBeEmptyDOMElement();
    const failed = { at: AT, since: AT, tries: 1, message: 'sync: the network is gone', for_a_person: false };
    await told(it, daemon, { automatic: { on: true, failed } });
    expect(spoken()).toBe(before);
    expect(before).toHaveTextContent('The network is gone');
    expect(panel().getByText(/did not work/)).toHaveAttribute('aria-live', 'off');
  });
});

/** What changed under `region` that a screen reader reads out: nothing in a part that is off. */
function readOut(region: HTMLElement): () => string[] {
  const heard: string[] = [];
  const read = (changes: MutationRecord[]): void => {
    for (const { target } of changes) {
      const near = target instanceof Element ? target : target.parentElement;
      if (near?.closest('[aria-live], [role="status"]') === region) heard.push(region.textContent);
    }
  };
  const watch = new MutationObserver(read);
  watch.observe(region, { childList: true, characterData: true, subtree: true });
  return () => {
    read(watch.takeRecords());
    return heard.splice(0);
  };
}

describe('the line beside Sync now is read out', () => {
  beforeEach(() => void vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] }));
  afterEach(() => void vi.useRealTimers());

  it('when a sync begins and when it ends, and not when only its time changes', async () => {
    const ended = (by: 'request' | 'automatic') => ({ at: new Date().toISOString(), by, ok: true, result: did() }) as const;
    const daemon = syncDaemon(syncStatus());
    const it = await open(daemon.script);
    const line = panel().getByRole('status');
    const heard = readOut(line);
    await told(it, daemon, { running: runs });
    expect(heard()).toContain('Syncing. You can go on working.');
    await told(it, daemon, { running: null, last: ended('request') });
    expect(heard()).toContain('Synced just now. Nothing new: no tasks came in, and there was nothing to send.');

    await act(() => vi.advanceTimersByTimeAsync(5 * 60_000));
    expect(line).toHaveTextContent(/^Synced 5m ago\. Nothing new/);
    expect(heard()).toEqual([]);

    // One that began and ended between two looks did the same, and is an end too.
    await told(it, daemon, { last: ended('request') });
    expect(line).toHaveTextContent(/^Synced just now\. Nothing new/);
    expect(heard()).not.toEqual([]);
  });
});
