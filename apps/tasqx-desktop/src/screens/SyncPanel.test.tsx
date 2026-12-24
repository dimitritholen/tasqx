import { act, screen, waitFor, within } from '@testing-library/react';

import type { SyncStatus } from '../api/sync';
import { baselineScript, live, settle, type Harness } from '../test/harness';
import { fails, taskList, taskRow, type Script } from '../test/scripted';
import { AT, did, NOT_SET_UP, SYNC_CAPABILITIES, syncDaemon, syncStatus } from '../test/sync';

const PAGE = taskList([taskRow({ short_id: 1 })]);
const open = async (script: Script, hash = '#/settings'): Promise<Harness> => {
  const it = await live(baselineScript(PAGE, script), hash);
  await settle();
  return it;
};
const panel = () => within(screen.getByRole('region', { name: 'Sync' }));
const now = () => panel().getByRole('button', { name: 'Sync now' });

/** The daemon says that a sync began or ended, and what it says then is read. */
async function told({ transport }: Harness, daemon: { now: SyncStatus }, change: Partial<SyncStatus>): Promise<void> {
  daemon.now = { ...daemon.now, ...change };
  await act(async () => {
    transport.pushSync({ running: daemon.now.running, last: daemon.now.last });
    await Promise.resolve();
  });
  await settle();
}

describe('Settings, Sync', () => {
  it('says that sync is not set up and how to do it, and offers nothing that does nothing', async () => {
    await open(syncDaemon(NOT_SET_UP).script);
    expect(panel().getByText(/Sync is not set up/)).toBeInTheDocument();
    expect(panel().getByText('tasqx sync setup')).toBeInTheDocument();
    expect(panel().queryByRole('button')).toBeNull();
    expect(panel().queryByRole('checkbox')).toBeNull();
  });

  it('says where the copy is, when it synced last, and whether it is encrypted', async () => {
    await open(syncDaemon(syncStatus()).script);
    expect(panel().getByText('C:\\Users\\me\\OneDrive\\tasqx')).toBeInTheDocument();
    expect(panel().getByText('Last synced').nextElementSibling).toHaveAttribute('title', new Date(AT).toLocaleString('en'));
    expect(panel().getByText(/Yes, only who has the sync passphrase/)).toBeInTheDocument();
    expect(panel().getByRole('status')).toHaveTextContent('No sync is running.');
  });

  it('names the bucket, and says so when only the connector knows', async () => {
    const daemon = syncDaemon(syncStatus({ connector: 'r2', place: { kind: 'bucket', bucket: 'mine', object_key: 'tasks.bin' } }));
    const it = await open(daemon.script);
    expect(panel().getByText('tasks.bin in the bucket mine')).toBeInTheDocument();
    await told(it, daemon, { connector: 'own', place: null });
    expect(panel().getByText('Not known. It goes through “own”.')).toBeInTheDocument();
  });

  it('starts one sync however often it is pressed, shows it, and then what it did', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open(daemon.script);
    await it.user.dblClick(now());
    await waitFor(() => expect(panel().getByRole('status')).toHaveTextContent('Syncing. You can go on working.'));
    await it.user.click(now());
    expect(it.transport.countOf('sync.start')).toBe(1);
    // Off for the hand and not for the focus, which would be lost.
    expect(now()).toHaveFocus();
    expect(now()).toHaveAttribute('aria-disabled', 'true');

    const result = did({ tasks_new: 2, tasks_updated: 1, pushed: true, renumbered: [{ id: 'u', from: 7, to: 12, title: 'Order paint' }] });
    await told(it, daemon, { running: null, last: { at: AT, by: 'request', ok: true, result }, renumbered: result.renumbered, renumbered_at: AT });
    expect(panel().getByRole('status')).toHaveTextContent('2 new tasks and 1 changed task came in. This computer sent its tasks.');
    expect(panel().getByRole('listitem')).toHaveTextContent('#7 is now #12 Order paint');
    expect(now()).not.toHaveAttribute('aria-disabled');
  });

  it('says that nothing changed, and that the last one was automatic', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open(daemon.script);
    it.transport.clearCalls();
    await told(it, daemon, { last: { at: AT, by: 'request', ok: true, result: did() } });
    // It is no reason to read the rest of the app again.
    expect(it.transport.methods).toEqual(['sync.status']);
    expect(panel().getByRole('status')).toHaveTextContent('Nothing new: no tasks came in, and there was nothing to send.');
    await told(it, daemon, { last: { at: AT, by: 'automatic', ok: true, result: did({ pushed: true }) } });
    expect(panel().getByRole('status')).toHaveTextContent(/^Synced automatically .* This computer sent its tasks\.$/);
  });

  it('shows on return a sync that ended or was started elsewhere meanwhile', async () => {
    const daemon = syncDaemon(syncStatus({ running: { by: 'request', since: AT } }));
    await open(daemon.script);
    act(() => void (window.location.hash = '#/tasks'));
    await settle();
    daemon.now = syncStatus({ running: { by: 'elsewhere', since: null } });
    act(() => void (window.location.hash = '#/settings'));
    await settle();
    await waitFor(() => expect(panel().getByRole('status')).toHaveTextContent('running in another program'));
    // No event tells of its end.
    daemon.now = syncStatus({ last: { at: AT, by: 'request', ok: true, result: did() } });
    await waitFor(() => expect(panel().getByRole('status')).toHaveTextContent('Nothing new'), { timeout: 4000 });
  });

  it('asks to update an older daemon, without an error', async () => {
    const it = await open({});
    expect(panel().getByText(/too old for this. Update tasqx/)).toBeInTheDocument();
    expect(panel().queryByRole('alert')).toBeNull();
    expect(it.transport.methods.filter((method) => method.startsWith('sync.'))).toEqual([]);
  });
});

describe('the switch for automatic sync', () => {
  it('shows what the daemon says holds, not what was pressed', async () => {
    const daemon = syncDaemon(syncStatus());
    const it = await open(daemon.script);
    const box = panel().getByRole('checkbox', { name: 'Sync automatically' });
    expect(box).not.toBeChecked();
    await it.user.click(box);
    await waitFor(() => expect(box).toBeChecked());
    expect(it.transport.calls.find(({ method }) => method === 'sync.automatic')?.params).toEqual({ on: true });
    // Something outranks it.
    it.transport.script['sync.automatic'] = () => daemon.now.automatic;
    await it.user.click(box);
    await settle();
    expect(box).toBeChecked();
  });

  it('says why it did not change', async () => {
    const it = await open({ ...syncDaemon(syncStatus()).script, 'sync.automatic': fails('bad_request', 'config.toml is not valid TOML and was left untouched') });
    const box = panel().getByRole('checkbox');
    await it.user.click(box);
    expect(await panel().findByText('This did not change. config.toml is not valid TOML and was left untouched')).toBeInTheDocument();
    expect(box).not.toBeChecked();
    expect(box).toBeInvalid();
  });

  it('is words with the command for a daemon that cannot change it', async () => {
    const methods = SYNC_CAPABILITIES.methods.filter((method) => method !== 'sync.automatic');
    await open({ ...syncDaemon(syncStatus()).script, 'core.capabilities': { ...SYNC_CAPABILITIES, methods } });
    expect(panel().queryByRole('checkbox')).toBeNull();
    expect(panel().getByText('tasqx config set sync.automatic true')).toBeInTheDocument();
  });
});
