import { ApiClient } from '../api/client';
import { note } from '../test/pane';
import { EDIT_CAPABILITIES, fails, ScriptedTransport, taskDetail, taskList, taskRow } from '../test/scripted';
import { DashboardStore } from './store';

/** Reads of the open task that overtake each other: the newest one asked for is what counts (D329). */

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

/** #2 open, at rev 5 unless it says otherwise; every later read waits in `answers`. */
async function opened(open = taskDetail({ short_id: 2, _rev: 5 })) {
  const answers: ((value: unknown) => void)[] = [];
  const transport = new ScriptedTransport({ 'core.capabilities': EDIT_CAPABILITIES, 'task.get': open });
  const client = new ApiClient(transport);
  await client.connect();
  await client.loadCapabilities();
  const store = new DashboardStore();
  store.attach(client);
  await store.selectTask(2);
  transport.script['task.get'] = () => new Promise((resolve) => answers.push(resolve));
  return { store, answers };
}

it('an older read of the task never lands over a newer one, in the pane or in its row', async () => {
  const { store, answers } = await opened();
  store.setTasks(taskList([taskRow({ short_id: 2 })]), 0);
  const older = store.task.refreshById('uuid-2');
  const newer = store.task.refreshById('uuid-2');
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  answers[1]!(taskDetail({ short_id: 2, title: 'Newer', _rev: 9 }));
  await newer;
  answers[0]!(taskDetail({ short_id: 2, title: 'Older', _rev: 6 }));
  await older;
  expect(store.getState().selected.data?.title).toBe('Newer');
  expect(store.getState().tasks.data[0]?.title).toBe('Newer');
});

it('an older read that answers after the task was found to be gone does not bring it back', async () => {
  const { store, answers } = await opened();
  void store.task.refresh();
  void store.task.refresh();
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  answers[1]!(fails('not_found', 'no task uuid-2'));
  // The number is asked for once more: it may be another task's now.
  await vi.waitFor(() => expect(answers).toHaveLength(3));
  answers[2]!(fails('not_found', 'no task 2'));
  await vi.waitFor(() => expect(store.getState().selected.error?.code).toBe('not_found'));
  answers[0]!(taskDetail({ short_id: 2, _rev: 6 }));
  await flush();
  expect(store.getState().selected).toMatchObject({ data: null, error: { code: 'not_found' } });
});

it('an older read still counts when the newer one failed', async () => {
  const { store, answers } = await opened();
  store.setTasks(taskList([taskRow({ short_id: 2 })]), 0);
  void store.task.refresh();
  void store.task.refresh();
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  answers[1]!(fails('internal', 'disk full'));
  await flush();
  answers[0]!(taskDetail({ short_id: 2, title: 'Changed', _rev: 6 }));
  await flush();
  expect(store.getState().selected).toMatchObject({ loading: false, data: { title: 'Changed' } });
  expect(store.getState().tasks.data[0]?.title).toBe('Changed');
});

it('a read from the store before changes no row, copy or form of the one open now', async () => {
  for (const late of [taskDetail({ short_id: 2, title: 'Of A', _rev: 9 }), fails('not_found', 'no task uuid-2')]) {
    const { store, answers } = await opened();
    void store.task.refresh();
    await vi.waitFor(() => expect(answers).toHaveLength(1));
    store.task.forget();
    // The other store is a copy of the first, so it has the same task.
    store.setTasks(taskList([taskRow({ short_id: 2, title: 'Of B' })]), 0);
    store.edits.open(taskDetail({ short_id: 2, _rev: 5 }));
    answers[0]!(late);
    await flush();
    expect(store.getState().tasks.data[0]?.title).toBe('Of B');
    expect(store.task.newest('uuid-2')).toBeUndefined();
    expect(store.getState().drafts['uuid-2']?.gone).toBe(false);
  }
});

it('an older refusal does not take the draft from a task a newer read found', async () => {
  const { store, answers } = await opened();
  store.edits.open(store.getState().selected.data!);
  void store.task.refresh();
  void store.task.refresh();
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  answers[1]!(taskDetail({ short_id: 2, _rev: 9 }));
  await vi.waitFor(() => expect(store.getState().selected.data?._rev).toBe(9));
  answers[0]!(fails('not_found', 'no task uuid-2'));
  await flush();
  expect(store.getState().drafts['uuid-2']?.gone).toBe(false);
  expect(answers).toHaveLength(2);
});

describe('"Show older" while a refresh is out (#270)', () => {
  const [newest, older] = [note('n2', 'Newest'), note('n1', 'Older')];
  const first = taskDetail({ short_id: 2, _rev: 5, annotations: [newest], annotations_total: 2, annotations_next_offset: 1 });
  const whole = { ...first, annotations: [newest, older], annotations_next_offset: null };
  const disk = () => fails('internal', 'disk full');

  /** Both reads are out: "Show older" as the first answer, the refresh as the second. */
  async function both() {
    const it = await opened(first);
    void it.store.task.loadOlder();
    void it.store.task.refresh();
    await vi.waitFor(() => expect(it.answers).toHaveLength(2));
    const say = async (at: number, value: unknown) => {
      it.answers[at]!(value);
      await flush();
    };
    return { ...it, say, pane: () => it.store.getState().selected };
  }

  it('its notes are added, also when the refresh then fails', async () => {
    const { say, pane } = await both();
    await say(0, whole);
    await say(1, disk());
    expect(pane()).toMatchObject({ loading: false, error: null, data: { annotations: [{ id: 'n2' }, { id: 'n1' }] } });
  });

  it('its failure is said, until the refresh brings the notes', async () => {
    const { say, pane } = await both();
    await say(0, disk());
    expect(pane()).toMatchObject({ loading: false, error: { code: 'internal' } });
    await say(1, whole);
    expect(pane()).toMatchObject({ loading: false, error: null, data: { annotations_next_offset: null } });
  });

  it('it is still loading when only the refresh failed', async () => {
    const { say, pane } = await both();
    await say(1, disk());
    expect(pane().loading).toBe(true);
    await say(0, whole);
    expect(pane()).toMatchObject({ loading: false, data: { annotations_next_offset: null } });
  });

  it('its failure says nothing once the refresh has the notes', async () => {
    const { say, pane } = await both();
    await say(1, whole);
    await say(0, disk());
    expect(pane()).toMatchObject({ loading: false, error: null, data: { annotations_next_offset: null } });
  });

  it('of three reads the one that answers counts, when the others fail in any order', async () => {
    for (const order of [[1, 2, 0], [2, 1, 0], [1, 0, 2], [2, 0, 1]]) {
      const { store, answers, say, pane } = await both();
      store.setTasks(taskList([taskRow({ short_id: 2 })]), 0);
      void store.task.refresh();
      await vi.waitFor(() => expect(answers).toHaveLength(3));
      for (const at of order) await say(at, at === 0 ? { ...whole, title: 'Changed' } : disk());
      expect(pane()).toMatchObject({ loading: false, error: null, data: { title: 'Changed', annotations_next_offset: null } });
      expect(store.getState().tasks.data[0]?.title).toBe('Changed');
    }
  });
});
