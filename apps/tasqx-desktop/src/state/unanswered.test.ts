import { ApiClient } from '../api/client';
import { EDIT_CAPABILITIES, fails, ScriptedTransport, taskDetail } from '../test/scripted';
import { FORM } from './editDrafts';
import { paneKey } from './paneFields';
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
  return { transport, store, type, write };
}

it('is said at its own deadline, not after the read that follows it', async () => {
  const { store, write } = await editing();
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(29_900);
  expect(write()).toMatchObject({ busy: true });
  await vi.advanceTimersByTimeAsync(200);
  expect(write()).toMatchObject({ busy: false, open: true, error: { message: expect.stringContaining('may already be saved') as string } });
});

it('outlives Discard and reopening, before the deadline and after it', async () => {
  const { store, type, write } = await editing();
  void store.edits.save('uuid-2');
  store.edits.discard('uuid-2');
  type('Later');
  await vi.advanceTimersByTimeAsync(30_000);
  expect(write()).toEqual({ busy: false, error: null, open: true });
  store.edits.discard('uuid-2');
  expect(write()).toMatchObject({ open: true });
  store.fields.settle('uuid-2', FORM);
  expect(write()).toMatchObject({ open: true });
});

it('stays open through a refusal, and ends with a save that is answered or when the reader has read it', async () => {
  const { transport, store, type, write } = await editing();
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(30_000);
  transport.script['task.get'] = taskDetail({ short_id: 2, title: 'Sent', _rev: 8 });
  transport.script['task.modify'] = fails('conflict', 'it moved on');
  await store.edits.save('uuid-2');
  expect(write()).toMatchObject({ busy: false, open: true, error: { code: 'conflict' } });
  transport.script['task.modify'] = { short_id: 2, _rev: 9 };
  await store.edits.save('uuid-2', 8);
  expect(write()).toBeUndefined();

  type('Again');
  transport.script['task.modify'] = silence;
  void store.edits.save('uuid-2');
  await vi.advanceTimersByTimeAsync(30_000);
  store.fields.read('uuid-2');
  expect(write()).toMatchObject({ open: true });
  store.fields.settle('uuid-2', FORM);
  store.fields.read('uuid-2');
  expect(write()).toBeUndefined();
});
