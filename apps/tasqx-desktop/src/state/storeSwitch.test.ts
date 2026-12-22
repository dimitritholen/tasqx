import { ApiClient } from '../api/client';
import type { Capabilities } from '../api/envelope';
import { EDIT_CAPABILITIES, ScriptedTransport, taskDetail } from '../test/scripted';
import { DashboardStore } from './store';
import type { DashboardState } from './store';

/**
 * Another store open is another dataset (D336): everything read from the one
 * before goes in one step, whatever slice it is in, and only where the window
 * is and what was typed and sent stays. A slice added later is in the initial
 * state, so this goes red when it survives a switch.
 */

const A = { store: '/a.db', store_id: 'a' };
const B = { store: '/b.db', store_id: 'b' };
/** What a switch keeps: the address, and what draftOwner keeps per store. */
const KEPT = new Set(['route', 'drafts', 'owner', 'ownerLabel', 'elsewhere', 'paneText', 'paneWrites', 'unanswered', 'acknowledged', 'forms', 'comparing', 'switches']);

async function onStore(store: DashboardStore, client: ApiClient, which: typeof A): Promise<void> {
  const caps: Capabilities = { ...(await client.loadCapabilities()), ...which };
  store.fields.onStore(client, caps);
}

/** A store on A with every slice it has holding something read from A. */
async function readFromA() {
  const transport = new ScriptedTransport({ 'core.capabilities': EDIT_CAPABILITIES, 'task.get': taskDetail({ short_id: 2, title: 'Of A' }) });
  const client = new ApiClient(transport);
  await client.connect();
  const store = new DashboardStore();
  const fresh = store.getState();
  store.attach(client);
  await onStore(store, client, A);
  await store.selectTask(2);
  const filled = Object.fromEntries(Object.keys(fresh).filter((key) => !KEPT.has(key)).map((key) => [key, { readFrom: 'A' }]));
  (store as unknown as { set: (patch: Partial<DashboardState>) => void }).set(filled as Partial<DashboardState>);
  await store.reads.run('panel', async () => 'of A');
  store.asked.page = 'page of A';
  return { store, client, fresh };
}

it('drops every slice read from the store before, and keeps the address and what was typed', async () => {
  const { store, client, fresh } = await readFromA();
  const route = store.getState().route;
  await onStore(store, client, B);
  const state = store.getState();
  for (const key of Object.keys(fresh) as (keyof DashboardState)[]) {
    if (!KEPT.has(key)) expect(state[key], key).toEqual(fresh[key]);
  }
  expect(state.route).toBe(route);
  expect(store.reads.get('panel').data).toBeUndefined();
  expect(store.task.newest('uuid-2')).toBeUndefined();
  expect(store.asked).toEqual({ page: null, sel: null, notes: null, memory: null });
});

it('keeps all of it on a reconnect to the same store', async () => {
  const { store, client } = await readFromA();
  const before = store.getState();
  await client.connect();
  await onStore(store, client, A);
  expect(store.getState()).toBe(before);
  expect(store.reads.get('panel').data).toBe('of A');
  expect(store.task.newest('uuid-2')?.title).toBe('Of A');
});
