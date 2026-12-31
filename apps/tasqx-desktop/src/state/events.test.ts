import { PAGE_SIZE } from '../api/baseline';
import { COUNTS, live, opened, reads, settle, SUMMARY } from '../test/attached';
import { NOTE_CAPABILITIES, noteList, taskDetail, taskList, taskRow } from '../test/scripted';
import { REFRESH_DEBOUNCE_MS } from './debounce';
import { DEFAULT_NOTE_FILTERS } from './notes';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

const STEPS = { ...NOTE_CAPABILITIES, methods: [...NOTE_CAPABILITIES.methods, 'event.steps'], params: { ...NOTE_CAPABILITIES.params, 'event.steps': ['limit'] } };

describe('attachEvents', () => {
  it('re-reads the page and the counts for a change to a row, and not the open task it does not name', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    transport.clearCalls();
    transport.pushEvent({ entity: 'task', op: 'start', short_id: 2, _rev: 6 });
    await settle();
    expect(reads(transport)).toEqual([]);
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(reads(transport).sort()).toEqual(['page', ...COUNTS].sort());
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

  it('an undo from elsewhere takes the Undo button of its step away', async () => {
    const { transport, store, detach } = await live({ 'core.capabilities': STEPS, 'event.steps': { next: null, steps: [{ step: 4, state: 'undone' }] } });
    store.task.steps.wrote('task.done', {}, { result: { short_id: 1 }, step: 4 });
    transport.pushEvent({ entity: 'task', op: 'undo', short_id: 1, _rev: 10 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.task.steps.get()).toMatchObject({ text: 'Done #1', step: null });
    detach();
  });

  it('does not read the open task again for a change its detail already holds', async () => {
    const { transport, store, detach } = await live();
    await store.selectTask(1);
    transport.clearCalls();
    // `task.get` answered revision 9.
    transport.pushEvent({ entity: 'task', op: 'start', short_id: 1, _rev: 9 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(transport.countOf('task.get')).toBe(0);
    detach();
  });

  it('a stop buffered while synchronizing re-reads the row and the counts though the open task already holds it (D307)', async () => {
    // Codex review round 3, finding 2: the baseline read its report, #1 was
    // stopped, and the baseline then read #1 as stopped. The replayed event
    // matched the revision on screen, so the report still said 1 running.
    let active = 1;
    let releaseDetail: ((value: unknown) => void) | null = null;
    let rowRev = 5;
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
    rowRev = 6;
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 6 });
    releaseDetail!(stopped);
    await vi.waitFor(() => expect(controller.getState().status).toBe('live'));
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.countOf('task.get')).toBe(0);
    expect(store.getState().tasks.data[0]?._rev).toBe(6);
    expect(store.getState().summary.data.report?.groups[0]?.count).toBe(0);
    detach();
  });

  it('a change to the open task refreshes the page, the counts and the inspector with it', async () => {
    const { transport, store, detach } = await live();
    await opened({ transport, store }, taskDetail({ short_id: 1, title: 'As selected', _rev: 5 }));
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'done', short_id: 1, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(reads(transport).sort()).toEqual(['page', 'task.get', ...COUNTS].sort());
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
    await opened({ transport, store }, taskDetail({ short_id: 1, title: 'As selected', _rev: 5 }));
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op, short_id: 1, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.countOf('task.get')).toBe(1);
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it('a stop still reaches its row when the selection moves before the refresh, and the newly open task is not read twice (D307)', async () => {
    // Codex review round 4, finding 1: #1 was stopped, the user clicked #2
    // inside the debounce, and #2 was read instead: row 1 stayed running.
    let title = 'Running';
    const { transport, store, detach } = await live({
      'task.list': () => taskList([taskRow({ short_id: 1, title }), taskRow({ short_id: 2 })]),
    });
    await store.selectTask(1);
    title = 'Stopped';
    transport.pushEvent({ entity: 'task', op: 'stop', short_id: 1, _rev: 10 });
    await store.selectTask(2);
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(transport.countOf('task.get')).toBe(0);
    expect(store.getState().tasks.data[0]?.title).toBe('Stopped');
    expect(store.getState().selected.data?.short_id).toBe(2);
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
    store.edits.open(store.getState().selected.data!);
    store.edits.setValue('uuid-1', 'title', 'My edit');
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'start', short_id: 1, _rev: 9 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(store.getState().selected.data?.title).toBe('Refetched');
    expect(store.getState().drafts['uuid-1']?.values['title']).toBe('My edit');
    detach();
  });

  it('follows the open task even when its row is not on the page', async () => {
    // The dashboard's working set drops a task the moment it is done, and the
    // inspector is still showing it: the detail has to follow the event.
    const { transport, store, detach } = await live();
    await opened({ transport, store }, taskDetail({ short_id: 90, title: 'Off the page', _rev: 5 }));
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'done', short_id: 90, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(reads(transport).sort()).toEqual(['page', 'task.get', ...COUNTS].sort());
    expect(transport.calls.find((call) => call.method === 'task.get')?.params).toMatchObject({ ref: 'uuid-90' });
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it('leaves an off-page task nobody is looking at to the page refresh', async () => {
    const { transport, store, detach } = await live();
    await opened({ transport, store }, taskDetail({ short_id: 1, title: 'Something else', _rev: 5 }));
    transport.clearCalls();

    transport.pushEvent({ entity: 'task', op: 'tag.add', short_id: 90, _rev: 2 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(reads(transport)).toEqual(['page']);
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

    expect(reads(transport).sort()).toEqual(['page', ...COUNTS].sort());
    expect(transport.calls.find((call) => call.params['limit'] === PAGE_SIZE)?.params).toMatchObject({ filter: '@working', offset: 0 });
    detach();
  });

  it('refreshes the project list on a project event and nothing for a doc or a link while no task is open', async () => {
    const { transport, detach } = await live();

    transport.pushEvent({ entity: 'project', op: 'use', entity_id: 'p1' });
    transport.pushEvent({ entity: 'doc', op: 'memory.add', entity_id: 'd1' });
    transport.pushEvent({ entity: 'link', op: 'link.add', entity_id: 'l1' });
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
