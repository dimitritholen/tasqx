import { loadBaseline } from '../api/baseline';
import { ConnectionController } from '../api/connection';
import { attachEvents, REFRESH_DEBOUNCE_MS } from './events';
import { DEFAULT_NOTE_FILTERS } from './notes';
import { DashboardStore } from './store';
import {
  fails,
  NOTE_CAPABILITIES,
  noteList,
  project,
  ScriptedTransport,
  taskDetail,
  taskList,
  taskRow,
  type Script,
} from '../test/scripted';

const SUMMARY = {
  groups: [{ status: 'pending', count: 2, overdue: 0 }],
  generated: '2026-09-19T09:00:00.000Z',
  filter: '',
  all: false,
  store_empty: false,
};

/** Two rows on the page, both at _rev 5, so the revision rule has something to compare. */
const PAGE = [taskRow({ short_id: 1, _rev: 5 }), taskRow({ short_id: 2, _rev: 5 })];

function script(extra: Script = {}): Script {
  return {
    'project.list': { count: 1, store_empty: false, projects: [project('tasqx')] },
    'task.list': (params: Record<string, unknown>) =>
      params['filter'] === '@blocked' || params['filter'] === 'status:done'
        ? taskList([])
        : taskList(PAGE, { total: 2 }),
    'report.summary': SUMMARY,
    'task.get': (params: Record<string, unknown>) =>
      taskDetail({ short_id: Number(params['ref']), title: 'Refetched', _rev: 9 }),
    ...extra,
  };
}

async function live(extra: Script = {}): Promise<{
  transport: ScriptedTransport;
  store: DashboardStore;
  controller: ConnectionController;
  detach: () => void;
}> {
  const transport = new ScriptedTransport(script(extra));
  const store = new DashboardStore();
  const controller = new ConnectionController({
    transport,
    loadBaseline: (client) => loadBaseline(client, store),
  });
  const detach = attachEvents(controller, store);
  await controller.start();
  expect(controller.getState().status).toBe('live');
  transport.clearCalls();
  return { transport, store, controller, detach };
}

/** Let the handler's own promises settle; events are delivered synchronously. */
async function settle(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('attachEvents', () => {
  it('refetches a page row once when the event is newer (apply)', async () => {
    const { transport, store, detach } = await live();

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 2, _rev: 6 });
    await settle();

    expect(transport.methods).toEqual(['task.get']);
    expect(transport.calls[0]?.params).toMatchObject({ ref: 2 });
    expect(store.getState().tasks.data.map((row) => row.title)).toEqual(['Task 1', 'Refetched']);
    // The counts follow, debounced: a started task changes what is running.
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(transport.methods).toEqual(['task.get', 'report.summary']);
    detach();
  });

  it('a burst of status changes to rows on the page re-reads the counts once, and they land (D307)', async () => {
    // Found driving the app: start #3 (which stops the running #2), stop #3,
    // and the top bar and running card still said 1 running, because an
    // event for a row on the page re-read only that row.
    let active = 1;
    const { transport, store, detach } = await live({
      'report.summary': () => ({
        ...SUMMARY,
        groups: [
          { status: 'pending', count: 2 - active, overdue: 0 },
          ...(active > 0 ? [{ status: 'active', count: active, overdue: 0 }] : []),
        ],
      }),
    });
    expect(store.getState().summary.data.report?.groups.some((group) => group.status === 'active')).toBe(true);
    active = 0;
    transport.pushEvent({ entity: 'task', op: 'start', short_id: 2, _rev: 6 });
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 6 });
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 2, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.countOf('report.summary')).toBe(1);
    expect(store.getState().summary.data.report?.groups.some((group) => group.status === 'active')).toBe(false);
    detach();
  });

  it('ignores an event the page already has', async () => {
    const { transport, store, detach } = await live();

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 1, _rev: 5 });
    await settle();

    expect(transport.methods).toEqual([]);
    expect(store.getState().tasks.data[0]?.title).toBe('Task 1');
    detach();
  });

  it.each([
    // The page was read before the stop, the detail after it: the row is behind.
    ['only the open task holds', 5, ['task.get', 'report.summary']],
    // Both were read after it: nothing but the counts can be behind.
    ['the row holds too', 6, ['report.summary']],
  ])('a stop buffered while synchronizing re-reads the counts, and the row if it is behind: %s its revision (D307)', async (_name, rowRev, reads) => {
    // Codex review round 3, finding 2: the baseline read its report, #1 was
    // stopped, and the baseline then read #1 as stopped. The replayed event
    // matched the revision on screen, so the report still said 1 running.
    let active = 1;
    let releaseDetail: ((value: unknown) => void) | null = null;
    const stopped = taskDetail({ short_id: 1, title: 'Stopped', _rev: 6 });
    const { transport, store, controller, detach } = await live({
      'report.summary': () => ({ ...SUMMARY, groups: [{ status: 'active', count: active, overdue: 0 }] }),
      'task.list': () => taskList([taskRow({ short_id: 1, title: 'Stopped', _rev: rowRev })]),
      'task.get': () => (releaseDetail === null ? new Promise((resolve) => (releaseDetail = resolve)) : stopped),
    });
    store.setRoute({ sel: 1 });
    controller.resync('refresh');
    await vi.waitFor(() => expect(transport.countOf('task.get')).toBe(1));
    active = 0;
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 6 });
    releaseDetail!(stopped);
    await vi.waitFor(() => expect(controller.getState().status).toBe('live'));
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(reads);
    expect(store.getState().tasks.data[0]?._rev).toBe(6);
    expect(store.getState().summary.data.report?.groups[0]?.count).toBe(0);
    detach();
  });

  it('a reload op refetches the row and the open inspector with it', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'done', short_id: 1, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(['task.get', 'report.summary']);
    expect(store.getState().tasks.data[0]?.title).toBe('Refetched');
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it.each([
    ['start', 'start'],
    ['stop', 'stop'],
    ['annotate', 'annotation.add'],
    ['check add', 'check.add'],
    ['modify', 'modify'],
  ])('an external %s of the open task refreshes the inspector', async (_name, op) => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    store.setSelected(taskDetail({ short_id: 1, title: 'As selected', _rev: 5 }));
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op, short_id: 1, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.countOf('task.get')).toBe(1);
    expect(store.getState().tasks.data[0]?.title).toBe('Refetched');
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it('re-reads the task an event changed, not the one selected when the refresh fires (D307)', async () => {
    // Codex review round 4, finding 1: #1 was stopped, the user clicked #2
    // inside the debounce, and #2 was read instead: row 1 stayed running.
    const { transport, store, detach } = await live({
      'task.get': (params: Record<string, unknown>) =>
        taskDetail({ short_id: Number(params['ref']), title: `Read ${String(params['ref'])}`, _rev: 5 }),
    });
    await store.selectTask(1);
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 6 });
    await store.selectTask(2);
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.calls.filter((call) => call.method === 'task.get').map((call) => call.params['ref'])).toEqual([1]);
    expect(store.getState().tasks.data[0]?.title).toBe('Read 1');
    expect(store.getState().selected.data?.short_id).toBe(2);
    detach();
  });

  it('re-reads every open task an event changed inside one burst (D307)', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 10 });
    await store.selectTask(2);
    transport.pushEvent({ entity: 'task', op: 'start', short_id: 2, _rev: 10 });
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.calls.filter((call) => call.method === 'task.get').map((call) => call.params['ref'])).toEqual([1, 2]);
    detach();
  });

  it('a row re-read that lands after its task was opened reaches the inspector too (D307)', async () => {
    const answers: ((value: unknown) => void)[] = [];
    const { transport, store, detach } = await live({ 'task.get': () => new Promise((resolve) => answers.push(resolve)) });
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 2, _rev: 6 });
    void store.selectTask(2);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    // The selection's own read is still out; the event's answer is the newer copy.
    answers[0]!(taskDetail({ short_id: 2, title: 'Stopped', _rev: 6 }));
    await settle();
    expect(store.getState().selected.data?.title).toBe('Stopped');
    detach();
  });

  it('a burst of events for the open task re-reads it once', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    transport.clearCalls();

    for (const [op, rev] of [['start', 6], ['annotation.add', 7], ['check.add', 8]] as const) {
      transport.pushEvent({ entity: 'task', op, short_id: 1, _rev: rev });
    }
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS - 1);
    expect(transport.countOf('task.get')).toBe(0);
    await vi.advanceTimersByTimeAsync(1);

    expect(transport.countOf('task.get')).toBe(1);
    detach();
  });

  it('an open draft survives the refresh and sits beside the new server copy', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    store.editTask(1);
    store.setDraftValue(1, 'title', 'My edit');
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 1, _rev: 9 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(store.getState().selected.data?.title).toBe('Refetched');
    expect(store.getState().drafts[1]?.values['title']).toBe('My edit');
    detach();
  });

  it('follows the open task even when its row is not on the page', async () => {
    // The dashboard's working set drops a task the moment it is done, and the
    // inspector is still showing it: the detail has to follow the event.
    const { transport, store, detach } = await live();
    store.setSelected(taskDetail({ short_id: 90, title: 'Off the page', _rev: 5 }));
    store.setRoute({ sel: 90 });
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'done', short_id: 90, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(['task.get', 'task.list', 'report.summary']);
    expect(transport.calls[0]?.params).toMatchObject({ ref: 90 });
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it('leaves an off-page task nobody is looking at to the page refresh', async () => {
    const { transport, store, detach } = await live();
    store.setSelected(taskDetail({ short_id: 1, title: 'Something else', _rev: 5 }));
    store.setRoute({ sel: 1 });
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'add', short_id: 90, _rev: 1 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(['task.list', 'report.summary']);
    expect(store.getState().selected.data?.title).toBe('Something else');
    detach();
  });

  it('collapses a burst of off-page events into one page and summary refresh', async () => {
    const { transport, detach } = await live();

    for (const shortId of [90, 91, 92]) {
      transport.pushEvent({ entity: 'task', op: 'add', short_id: shortId, _rev: 1 });
    }
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS - 1);
    expect(transport.methods).toEqual([]);

    await vi.advanceTimersByTimeAsync(1);

    expect(transport.methods).toEqual(['task.list', 'report.summary']);
    expect(transport.calls[0]?.params).toMatchObject({ filter: '@working', offset: 0 });
    detach();
  });

  it('reloads the page when the refetch says the task is gone', async () => {
    // A deleted task answers not_found; the row cannot be patched, so the page
    // it was on is re-read instead of keeping a row nobody can verify.
    const { transport, detach } = await live({ 'task.get': fails('not_found', 'no task 1') });

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 1, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(['task.get', 'report.summary', 'task.list']);
    detach();
  });

  it('refreshes the project list on a project event and ignores doc and link ones', async () => {
    const { transport, detach } = await live();

    transport.pushEvent({ entity: 'project', op: 'add', entity_id: 'p1' });
    transport.pushEvent({ entity: 'doc', op: 'add', entity_id: 'd1' });
    transport.pushEvent({ entity: 'link', op: 'add', entity_id: 'l1' });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual(['project.list']);
    detach();
  });

  it('re-reads the notes list once per burst of note events, and only after the Notes screen has read one', async () => {
    const { transport, store, detach } = await live({ 'core.capabilities': NOTE_CAPABILITIES, 'note.list': noteList([]) });

    transport.pushEvent({ entity: 'note', op: 'note.add', entity_id: 'n1', short_id: 1 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(transport.countOf('note.list')).toBe(0);

    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    transport.clearCalls();
    transport.pushEvent({ entity: 'note', op: 'note.update', entity_id: 'n1', short_id: 1, _rev: 1 });
    transport.pushEvent({ entity: 'note', op: 'note.promote', entity_id: 'n1', short_id: 1, _rev: 2 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    // The heartbeat may have spoken in between; only the reads count here.
    expect(transport.methods.filter((method) => method !== 'core.capabilities')).toEqual(['note.list']);
    detach();
  });

  it('stops listening once detached', async () => {
    const { transport, detach } = await live();
    detach();

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 2, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.methods).toEqual([]);
  });
});
