import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { PAGE_SIZE } from '../api/baseline';
import { STALE_AFTER } from '../api/changes';
import { daemon, live } from '../test/attached';
import { fails, taskDetail, taskList } from '../test/scripted';
import { REFRESH_DEBOUNCE_MS, REFRESH_MAX_WAIT_MS } from './debounce';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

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
    store.edits.open(store.getState().selected.data!);
    store.edits.setValue('uuid-2', 'title', 'My edit');
    server.tasks.delete(2);
    transport.pushEvent({ entity: 'task', op: 'undo', short_id: 1, _rev: 7 });
    await vi.advanceTimersByTimeAsync(REFRESH_DEBOUNCE_MS);
    expect(store.getState().drafts['uuid-2']).toMatchObject({ gone: true, values: { title: 'My edit' } });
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
    const source = readFileSync(resolve(process.cwd(), '../../crates/tasqx-core/src/engine/undo/ops.rs'), 'utf8');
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
