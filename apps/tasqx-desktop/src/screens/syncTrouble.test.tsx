import { screen, waitFor, within } from '@testing-library/react';

import { baselineScript, live, settle, type Harness } from '../test/harness';
import { fails, taskList, taskRow, type Script } from '../test/scripted';
import { AT, did, syncDaemon, syncStatus } from '../test/sync';

const open = async (script: Script, hash: string): Promise<Harness> => {
  const it = await live(baselineScript(taskList([taskRow({ short_id: 1 })]), script), hash);
  await settle();
  return it;
};
const panel = () => within(screen.getByRole('region', { name: 'Sync' }));
const NOTICE = 'Sync has stopped and waits for you.';
const failed = { at: AT, since: AT, tries: 3, message: 'sync: the network is gone', for_a_person: false };
const problem = { code: 'bad_request', message: 'sync: this store has no passphrase. Run `tasqx sync setup dir`' };

/** Each needs a person: what the daemon knows, what automatic sync ended in, and what the last one did. */
const NEEDS_A_PERSON = {
  'a problem known before any sync': syncStatus({ problem, last: { at: AT, by: 'request', ok: true, result: did({ tasks_new: 3 }) } }),
  'an automatic sync that waits': syncStatus({ automatic: { on: true, failed: { ...failed, message: problem.message, for_a_person: true } } }),
  'a sync that was refused': syncStatus({ last: { at: AT, by: 'request', ok: false, error: problem } }),
};

describe('trouble with sync', () => {
  it.each(Object.entries(NEEDS_A_PERSON))('leads from any screen to what to do: %s', async (_, status) => {
    const it = await open(syncDaemon(status).script, '#/tasks');
    expect(await screen.findByText(NOTICE)).toBeInTheDocument();
    await it.user.click(screen.getByRole('link', { name: 'See what to do' }));
    await waitFor(() => expect(panel().getByRole('alert')).toHaveTextContent('Sync waits for you.'));
    expect(panel().getByRole('alert')).toHaveTextContent('This store has no passphrase. Run `tasqx sync setup dir`');
    expect(panel().getByRole('alert')).not.toHaveTextContent('bad_request');
    expect(panel().getByRole('status')).toBeEmptyDOMElement();
    expect(screen.getByRole('heading', { name: 'Sync' })).toHaveFocus();
    expect(screen.queryByText(NOTICE)).toBeNull();
  });

  it('says before any sync that the program of the connector is not there, and what helps', async () => {
    const missing = { code: 'not_found', message: 'no connector tasqx-remote-dir on PATH; install it or check its name' };
    await open(syncDaemon(syncStatus({ synced_at: null, problem: missing })).script, '#/settings');
    expect(panel().getByRole('alert')).toHaveTextContent(/No connector tasqx-remote-dir .* second small program.* Put it beside tasqx/);
    expect(panel().getByRole('alert')).not.toHaveTextContent('not_found');
    expect(panel().getByText('Not yet')).toBeInTheDocument();
    expect(panel().getByRole('status')).toBeEmptyDOMElement();
  });

  it('is calm and stays in Settings while it is tried again', async () => {
    const { script } = syncDaemon(syncStatus({ automatic: { on: true, failed }, last: { at: AT, by: 'automatic', ok: false, error: { code: 'internal', message: failed.message } } }));
    await open(script, '#/settings');
    expect(panel().getByText(/did not work 3 times.*It tries again automatically, so you do not have to do anything/)).toBeInTheDocument();
    expect(panel().getAllByText('The network is gone')).toHaveLength(1);
    expect(panel().queryByRole('alert')).toBeNull();
  });

  it('says nothing elsewhere of a failure that is tried again, or of automatic sync that is off', async () => {
    const it = await open(syncDaemon(syncStatus({ automatic: { on: true, failed } })).script, '#/tasks');
    expect(it.transport.countOf('sync.status')).toBe(1);
    expect(screen.queryByText(NOTICE)).toBeNull();
  });

  it('says how a sync that somebody asked for failed, and what to do', async () => {
    const { script } = syncDaemon(syncStatus({ last: { at: AT, by: 'request', ok: false, error: { code: 'internal', message: 'sync: the folder is gone' } } }));
    await open(script, '#/settings');
    expect(panel().getByRole('status')).toHaveTextContent('The last sync did not finish.');
    expect(panel().getByText(/Press Sync now to try again/)).toBeInTheDocument();
    expect(panel().getByText('The folder is gone')).toBeInTheDocument();
  });

  it('says that how sync stands cannot be read', async () => {
    await open({ ...syncDaemon(syncStatus()).script, 'sync.status': fails('internal', 'sync: tasks.db.sync.json is not a valid sync state') }, '#/settings');
    expect(panel().getByRole('alert')).toHaveTextContent('tasks.db.sync.json is not a valid sync state');
  });
});
