import { ApiClient, type LostListener } from '../api/client';
import { ApiError } from '../api/envelope';
import { EDIT_CAPABILITIES, fails, ScriptedTransport, taskDetail } from '../test/scripted';
import { FORM, paneKey } from './paneFields';
import { DashboardStore } from './store';

/** A write that gets no answer: its outcome stays open, and is known at its own deadline (D329). */

const silence = () => new Promise(() => undefined);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** #2 open with a new title typed, on a daemon that answers nothing from now on. */
async function editing() {
  const transport = new ScriptedTransport({ 'core.capabilities': EDIT_CAPABILITIES, 'task.get': taskDetail({ short_id: 2, _rev: 7 }) });
  const client = new ApiClient(transport);
  await client.connect();
  await client.loadCapabilities();
  const store = new DashboardStore();
  store.attach(client);
  await store.selectTask(2);
  const type = (title: string) => {
    store.edits.open(store.getState().selected.data!);
    store.edits.setValue('uuid-2', 'title', title);
  };
  type('Sent');
  transport.script['task.modify'] = silence;
  transport.script['task.get'] = silence;
  const write = () => store.getState().paneWrites[paneKey('uuid-2', FORM)];
  const open = () => store.getState().unanswered['uuid-2'] !== undefined;
  return { transport, store, type, write, open };
}

it('is said at its own deadline, not after the read that follows it', async () => {
  const { store, write, open } = await editing();
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(29_900);
  expect(write()).toMatchObject({ busy: true });
  expect(open()).toBe(false);
  await vi.advanceTimersByTimeAsync(200);
  expect(write()).toBeUndefined();
  expect(open()).toBe(true);
});

it('outlives Discard and reopening, before the deadline and after it', async () => {
  const { store, type, write, open } = await editing();
  void store.edits.save('uuid-2');
  store.edits.discard('uuid-2');
  type('Later');
  await vi.advanceTimersByTimeAsync(30_000);
  expect(write()).toBeUndefined();
  expect(open()).toBe(true);
  store.edits.discard('uuid-2');
  expect(open()).toBe(true);
  store.fields.settle('uuid-2', FORM);
  expect(open()).toBe(true);
});

it('stays open through a refusal and a save that is answered, and ends when the reader has checked', async () => {
  const { transport, store, type, write, open } = await editing();
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(30_000);
  transport.script['task.get'] = taskDetail({ short_id: 2, title: 'Sent', _rev: 8 });
  transport.script['task.modify'] = fails('conflict', 'it moved on');
  await store.edits.save('uuid-2');
  expect(write()).toMatchObject({ busy: false, error: { code: 'conflict' } });
  expect(open()).toBe(true);
  transport.script['task.modify'] = { short_id: 2, _rev: 9 };
  await store.edits.save('uuid-2', 8);
  expect(write()).toBeUndefined();
  expect(open()).toBe(true);

  type('Again');
  transport.script['task.modify'] = silence;
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(30_000);
  store.fields.checked('uuid-2');
  expect(open()).toBe(false);
  expect(store.getState().drafts['uuid-2']?.values.title).toBe('Again');
});

it('is kept for the store whose connection it went out on, also when another store is open by the time it is told', async () => {
  const transport = new ScriptedTransport({ 'core.capabilities': { ...EDIT_CAPABILITIES, store: '/a.db', store_id: 'a' } });
  const client = new ApiClient(transport);
  await client.connect();
  const store = new DashboardStore();
  store.attach(client);
  store.fields.onStore(client, await client.loadCapabilities());
  const sentOn = client.connection;
  await client.connect();
  store.fields.onStore(client, { ...(await client.loadCapabilities()), store: '/b.db', store_id: 'b' });
  // The client tells of a write that went out on the first connection only now that the second is open.
  const { lostListeners } = client as unknown as { lostListeners: Set<LostListener> };
  for (const listener of lostListeners) listener(new ApiError('transport_unavailable', 'gone'), 'note.add', {}, sentOn);
  expect(store.getState().unanswered).toEqual({});
  expect(Object.values(store.getState().elsewhere).map(({ label, unanswered }) => [label, unanswered])).toEqual([['for /a.db', { 'note.add': 'a note' }]]);
});
