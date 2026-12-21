import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { loadBaseline, PAGE_SIZE } from '../api/baseline';
import { STALE_AFTER } from '../api/changes';
import { ConnectionController } from '../api/connection';
import { REFRESH_DEBOUNCE_MS, REFRESH_MAX_WAIT_MS } from './debounce';
import { attachEvents } from './events';
import { addDays, startOfDay } from './days';
import type { TaskDetail } from '../api/types';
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

/** What was read, by what it was read for; the heartbeat may speak in between. */
function reads(transport: ScriptedTransport): string[] {
  return transport.calls
    .filter((call) => call.method !== 'core.capabilities')
    .map((call) =>
      call.method !== 'task.list' ? call.method : call.params['limit'] === PAGE_SIZE ? 'page' : `total ${String(call.params['filter']).replace(/^completed.*/, 'completed')}`,
    );
}
const NEXT_DUE = 'due.after:now (status:pending or status:active or status:backlog)';
const COUNTS = [`total ${NEXT_DUE}`, 'total completed', 'report.summary', 'total @blocked', 'total completed', 'total @working'];

/** A daemon with state: `task.list` leaves out what is not open, `task.get` what does not exist. */
function daemon(rows: TaskDetail[]): { tasks: Map<number, TaskDetail>; script: Script } {
  const tasks = new Map(rows.map((row) => [row.short_id, row]));
  const open = () => [...tasks.values()].filter((row) => row.status !== 'done');
  return {
    tasks,
    script: {
      'task.list': (params: Record<string, unknown>) =>
        params['filter'] === 'completed.after:now'
          ? taskList([])
          : params['filter'] === '@blocked'
          ? taskList(open().filter((row) => row.blocked))
          : String(params['filter']).startsWith('completed.after:')
            ? taskList([...tasks.values()].filter((row) => row.status === 'done'))
            : taskList(open()),
      'task.get': (params: Record<string, unknown>) =>
        tasks.get(Number(params['ref'])) ?? fails('not_found', `no task with short id ${String(params['ref'])}`),
    },
  };
}

describe('what an event makes out of date (D307)', () => {
  it('a task completed elsewhere leaves the working page and its total, and its open detail stays', async () => {
    // Codex review round 5, finding 1: the row was replaced in place, so a
    // done task stayed in @working and in "2 tasks".
    const server = daemon([taskDetail({ short_id: 1 }), taskDetail({ short_id: 2 })]);
    const { store, transport, detach } = await live(server.script);
    await store.selectTask(2);
    server.tasks.set(2, taskDetail({ short_id: 2, status: 'done', _rev: 6 }));
    transport.pushEvent({ entity: 'task', op: 'done', short_id: 2, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(store.getState().tasks.data.map((row) => row.short_id)).toEqual([1]);
    expect(store.getState().taskPage.total).toBe(1);
    expect(store.getState().selected).toMatchObject({ data: { short_id: 2, status: 'done' }, error: null });
    // The card totals move with it (#147).
    expect(store.getState().summary.data.completed).toBe(1);
    detach();
  });

  it('an undo that deletes the open successor says it is gone', async () => {
    // Round 5, finding 2: the undo is published on #1, the task it restored.
    const server = daemon([taskDetail({ short_id: 1, status: 'done' }), taskDetail({ short_id: 2 })]);
    const { store, transport, detach } = await live(server.script);
    await store.selectTask(2);
    server.tasks.set(1, taskDetail({ short_id: 1, _rev: 7 }));
    server.tasks.delete(2);
    transport.pushEvent({ entity: 'task', op: 'undo', short_id: 1, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);

    expect(store.getState().tasks.data.map((row) => row.short_id)).toEqual([1]);
    expect(store.getState().selected.error?.code).toBe('not_found');
    detach();
  });

  it('a draft of a task that is gone says so without waiting for a Save', async () => {
    const server = daemon([taskDetail({ short_id: 1, status: 'done' }), taskDetail({ short_id: 2 })]);
    const { store, transport, detach } = await live(server.script);
    await store.selectTask(2);
    store.editTask(2);
    store.setDraftValue(2, 'title', 'My edit');
    server.tasks.delete(2);
    transport.pushEvent({ entity: 'task', op: 'undo', short_id: 1, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.getState().drafts[2]).toMatchObject({ gone: true, values: { title: 'My edit' } });
    detach();
  });

  it('completing its blocker re-reads the open task, which has no event of its own', async () => {
    const waiting = taskDetail({ short_id: 2, blocked: true, depends_on: [1] });
    const server = daemon([taskDetail({ short_id: 1 }), waiting]);
    const { store, transport, detach } = await live(server.script);
    await store.selectTask(2);
    server.tasks.set(1, taskDetail({ short_id: 1, status: 'done', _rev: 6 }));
    server.tasks.set(2, { ...waiting, blocked: false });
    transport.pushEvent({ entity: 'task', op: 'done', short_id: 1, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.getState().selected.data?.blocked).toBe(false);
    expect(store.getState().tasks.data[0]?.blocked).toBe(false);
    expect(store.getState().summary.data.blocked).toBe(0);
    detach();
  });

  it.each([
    ['on the page', (at: number) => (at % 2) + 1],
    ['off the page', (at: number) => at + 90],
  ])('fifty events for tasks %s cost one page read, one read of the counts and at most one detail', async (_name, id) => {
    const { store, transport, detach } = await live();
    await store.selectTask(1);
    transport.clearCalls();
    for (let at = 0; at < 50; at += 1) {
      transport.pushEvent({ entity: 'task', op: at % 3 === 0 ? 'done' : 'modify', short_id: id(at), entity_id: `t${id(at)}`, _rev: at + 6 });
      await vi.advanceTimersByTimeAsync(5);
    }
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    const pages = transport.calls.filter((call) => call.method === 'task.list' && call.params['limit'] === PAGE_SIZE);
    expect(pages).toHaveLength(1);
    expect(transport.countOf('report.summary')).toBe(1);
    expect(transport.countOf('task.get')).toBeLessThanOrEqual(1);
    detach();
  });

  it('events that never pause still refresh, at most once per maximum wait', async () => {
    const { transport, detach } = await live();
    for (let at = 0; at < 50; at += 1) {
      transport.pushEvent({ entity: 'task', op: 'modify', short_id: 1, entity_id: 't1', _rev: at + 6 });
      await vi.advanceTimersByTimeAsync(100);
    }
    // Five seconds of events, 100 ms apart.
    const pages = transport.calls.filter((call) => call.method === 'task.list' && call.params['limit'] === PAGE_SIZE);
    expect(pages).toHaveLength(Math.floor(5_000 / REFRESH_MAX_WAIT_MS));
    detach();
  });

  it.each(['claim', 'renew', 'takeover', 'release', 'accept', 'duplicate', 'briefed', 'git.ref'])(
    'a %s is an event this build knows, not a reason to load everything again',
    async (op) => {
      const { controller, detach } = await live();
      controller.client.onEvent(() => undefined);
      const resyncs = controller.getState().resyncReasons.length;
      (controller as unknown as { handleEvent: (event: unknown) => void }).handleEvent({
        event: 'task.changed',
        data: { entity: 'task', op, short_id: 1, _rev: 6 },
      });
      expect(controller.getState().resyncReasons).toHaveLength(resyncs);
      detach();
    },
  );

  it('knows every op the engine writes, read from the table its own undo guard keeps complete', () => {
    const source = readFileSync(resolve(process.cwd(), '../../crates/tasqx-core/src/engine/undo.rs'), 'utf8');
    const from = source.indexOf('pub const UNDOABLE_OPS');
    const table = source.slice(from, source.indexOf('\n];', source.indexOf('pub const NOT_UNDOABLE')));
    const ops = [...table.matchAll(/^\s+"([a-z][a-z._]*)",\r?$/gm)].map((match) => match[1]!);
    expect(ops.length).toBeGreaterThan(40);
    const known = new Set(Object.values(STALE_AFTER).flatMap((entity) => Object.keys(entity)));
    expect(ops.filter((op) => !known.has(op))).toEqual([]);
  });

  it('archiving a project re-reads the page its tasks leave', async () => {
    const { transport, detach } = await live();
    transport.pushEvent({ entity: 'project', op: 'archive', entity_id: 'p1' });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(transport.countOf('project.list')).toBe(1);
    expect(transport.calls.some((call) => call.method === 'task.list' && call.params['limit'] === PAGE_SIZE)).toBe(true);
    detach();
  });

  it('a refresh behind the screen keeps the refusal and the empty state up while it reads', async () => {
    let refuse = false;
    let hold = false;
    const { store, transport, detach } = await live({
      'task.list': () => (hold ? new Promise(() => undefined) : refuse ? fails('not_found', 'no project named missing') : taskList([])),
    });
    refuse = true;
    transport.pushEvent({ entity: 'task', op: 'modify', short_id: 9, _rev: 6 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.getState().tasks.error?.code).toBe('not_found');
    hold = true;
    transport.pushEvent({ entity: 'task', op: 'modify', short_id: 9, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.getState().tasks).toMatchObject({ loading: false, error: { code: 'not_found' } });
    detach();
  });
});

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
    await store.selectTask(1);
    store.setSelected(taskDetail({ short_id: 1, title: 'As selected', _rev: 5 }));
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
    await store.selectTask(1);
    store.setSelected(taskDetail({ short_id: 1, title: 'As selected', _rev: 5 }));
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

  it('a row re-read that lands after its task was opened reaches the inspector too (D307)', async () => {
    const answers: ((value: unknown) => void)[] = [];
    const { store, detach } = await live({ 'task.get': () => new Promise((resolve) => answers.push(resolve)) });
    void store.refetchTask(2);
    void store.selectTask(2);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    // The selection's own read is still out.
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

    expect(reads(transport).sort()).toEqual(['page', 'task.get', ...COUNTS].sort());
    expect(transport.calls.find((call) => call.method === 'task.get')?.params).toMatchObject({ ref: 90 });
    expect(store.getState().selected.data?.title).toBe('Refetched');
    detach();
  });

  it('leaves an off-page task nobody is looking at to the page refresh', async () => {
    const { transport, store, detach } = await live();
    store.setSelected(taskDetail({ short_id: 1, title: 'Something else', _rev: 5 }));
    store.setRoute({ sel: 1 });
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

  it('refreshes the project list on a project event and ignores doc and link ones', async () => {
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

describe('time passes without an event (D328)', () => {
  const ahead = (due: string[], completed: string[] = []) => (params: Record<string, unknown>) => {
    const filter = String(params['filter']);
    if (filter.startsWith('due.after:now')) return taskList(due.map((iso) => taskRow({ short_id: 1, due: iso })));
    if (filter === 'completed.after:now') return taskList(completed.map((iso) => taskRow({ short_id: 1, status: 'done', completed: iso })));
    return taskList(PAGE, { total: 2 });
  };
  const start = new Date(2026, 11, 21, 12, 0).getTime();
  const inMinutes = (n: number) => new Date(start + n * 60_000).toISOString();

  it.each([
    ['deadline passes', ahead([inMinutes(10)], [inMinutes(30)])],
    ['completion dated ahead comes', ahead([inMinutes(20)], [inMinutes(30), inMinutes(10), inMinutes(15)])],
  ])('re-reads the counts, the page and the charts as the next %s, and not before', async (_, list) => {
    vi.setSystemTime(start);
    const { transport, store, detach } = await live({ 'task.list': list });
    const redrawn = vi.fn();
    store.reads.watch('charts', redrawn);

    await vi.advanceTimersByTimeAsync(599_000);
    expect(reads(transport)).toEqual([]);
    await vi.advanceTimersByTimeAsync(2000);
    expect(reads(transport)).toEqual(expect.arrayContaining(['page', ...COUNTS]));
    expect(redrawn).toHaveBeenCalledTimes(1);
    detach();
  });

  it('re-reads when the day ends, here or in UTC: then a date is late and the seven days move', async () => {
    vi.setSystemTime(start);
    const { transport, detach } = await live({ 'task.list': ahead([]) });
    await vi.advanceTimersByTimeAsync(addDays(startOfDay(start), 1) - start + 1000);
    expect(reads(transport).filter((read) => read === 'report.summary').length).toBeGreaterThanOrEqual(1);
    detach();
    transport.clearCalls();
    await vi.advanceTimersByTimeAsync(2 * 86_400_000);
    expect(reads(transport)).toEqual([]);
  });
});
