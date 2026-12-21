import { ConnectionController } from './connection';
import { loadBaseline, OPEN_FILTER, PAGE_SIZE, refreshCounts } from './baseline';
import { doneFilter } from '../state/days';
import { DashboardStore, selectCards } from '../state/store';
import {
  fails,
  project,
  ScriptedTransport,
  taskDetail,
  taskList,
  taskRow,
  type Script,
} from '../test/scripted';

const SUMMARY = {
  groups: [
    { status: 'pending', count: 7, overdue: 2 },
    { status: 'backlog', count: 3, overdue: 0 },
    { status: 'active', count: 1, overdue: 1 },
  ],
  generated: '2026-09-19T09:00:00.000Z',
  filter: '',
  all: false,
  store_empty: false,
};

const PAGE = [taskRow({ short_id: 1 }), taskRow({ short_id: 2 })];

/** One `task.list` script that answers the page and both card totals. */
function listByFilter(params: Record<string, unknown>): unknown {
  if (params['filter'] === '@blocked') return taskList([], { total: 4 });
  if (params['filter'] === 'completed.after:now') return taskList([]);
  if (String(params['filter']).startsWith('due.after:now')) return taskList([taskRow({ short_id: 1, due: '2026-12-24T09:00:00Z' })]);
  if (params['filter'] === '@working' && params['limit'] === 1) return taskList([], { total: 6 });
  if (params['filter'] === doneFilter()) {
    return taskList([taskRow({ short_id: 9, status: 'done' })], { total: 918 });
  }
  return taskList(PAGE, { total: 312, next_offset: 50 });
}

function happyScript(extra: Script = {}): Script {
  return {
    'project.list': { count: 1, store_empty: false, projects: [project('tasqx', { default: true })] },
    'task.list': listByFilter,
    'report.summary': SUMMARY,
    ...extra,
  };
}

function make(script: Script): {
  transport: ScriptedTransport;
  store: DashboardStore;
  controller: ConnectionController;
} {
  const transport = new ScriptedTransport(script);
  const store = new DashboardStore();
  const controller = new ConnectionController({
    transport,
    loadBaseline: (client) => loadBaseline(client, store),
  });
  return { transport, store, controller };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('loadBaseline', () => {
  it('makes the nine reads in order and only then goes live', async () => {
    const { transport, store, controller } = make(happyScript());

    await controller.start();

    expect(transport.methods).toEqual([
      'core.capabilities',
      'project.list',
      'task.list',
      'task.list',
      'task.list',
      'task.list',
      'task.list',
      'task.list',
      'report.summary',
    ]);
    expect(controller.getState().status).toBe('live');

    const [, , page, next, dated, blocked, completed, working, report] = transport.calls;
    expect(page?.params).toEqual({ filter: '@working', sort: ['-urgency'], limit: PAGE_SIZE, offset: 0 });
    expect(next?.params).toEqual({ filter: `due.after:now (${OPEN_FILTER})`, sort: ['due'], limit: 1, fields: ['due'] });
    expect(dated?.params).toEqual({ filter: 'completed.after:now', fields: ['completed'] });
    expect(working?.params).toEqual({ filter: '@working', limit: 1, fields: ['short_id'] });
    expect(report?.params).toEqual({ group_by: 'status', metrics: ['count', 'overdue'] });
    expect(blocked?.params).toEqual({ filter: '@blocked', limit: 1, fields: ['short_id'] });
    expect(completed?.params).toEqual({ filter: doneFilter(), limit: 1, fields: ['short_id'] });

    const state = store.getState();
    expect(state.tasks.data.map((row) => row.short_id)).toEqual([1, 2]);
    expect(state.taskPage).toEqual({ total: 312, offset: 0, next_offset: 50, store_empty: false, query: '@working|-urgency|0', at: expect.any(Number) });
    expect(state.projects.data.map((row) => row.name)).toEqual(['tasqx']);
    expect(selectCards(state)).toMatchObject({ open: 11, active: 1, overdue: 3, blocked: 4, completed: 918, working: 6 });
    expect(state.summary.data.nextMoment).toBe('2026-12-24T09:00:00Z');
    expect(state.tasks.loading).toBe(false);
    expect(state.summary.error).toBeNull();
  });

  it('reads the page the route asks for and loads the selection after the nine', async () => {
    const { transport, store, controller } = make(
      happyScript({ 'task.get': taskDetail({ short_id: 2, title: 'Selected' }) }),
    );
    store.setRoute({ filter: 'project:tasqx', sort: ['due'], page: 2, sel: 2 });

    await controller.start();

    expect(transport.methods.at(-1)).toBe('task.get');
    expect(transport.calls[2]?.params).toEqual({
      filter: 'project:tasqx',
      sort: ['due'],
      limit: PAGE_SIZE,
      offset: 100,
    });
    expect(transport.calls.at(-1)?.params).toEqual({ ref: 2, annotations_limit: 20 });
    expect(store.getState().selected.data?.title).toBe('Selected');
    expect(store.getState().taskPage.offset).toBe(100);
  });

  it.each([
    ['bad_request', 'unknown filter token: "statuz:open"'],
    ['not_found', 'no project named Home in filter'],
  ] as const)('goes live when the daemon refuses the page query with %s, says so verbatim and keeps the rows it had (D307)', async (code, message) => {
    // Found driving the app: a refused filter in view during a refresh failed
    // the baseline, and the window said "Offline" and retried it for ever.
    const { transport, store, controller } = make(
      happyScript({
        'task.list': (params: Record<string, unknown>) =>
          params['limit'] === PAGE_SIZE ? fails(code, message) : listByFilter(params),
      }),
    );
    store.setTasks(taskList([taskRow({ short_id: 41, title: 'Still here' })]), 0);

    await controller.start();

    const state = store.getState();
    expect(state.tasks.error?.code).toBe(code);
    expect(state.tasks.error?.message).toBe(message);
    expect(state.tasks.data.map((row) => row.title)).toEqual(['Still here']);
    expect(controller.getState().status).toBe('live');
    expect(transport.methods.filter((method) => method === 'core.capabilities')).toHaveLength(1);
    expect(state.summary.data.report).not.toBeNull();

    await controller.stop();
  });

  it('goes live after a report of 35 s: nothing waits behind it on the one connection', async () => {
    // The daemon answers a connection in order, so what is asked after the report is answered after it.
    let free = 0;
    const inTurn = (result: unknown) => new Promise((done) => setTimeout(() => done(result), Math.max(0, free - Date.now())));
    const { transport, controller } = make(
      happyScript({
        'task.list': (params: Record<string, unknown>) => inTurn(listByFilter(params)),
        'report.summary': () => {
          free = Date.now() + 35_000;
          return inTurn(SUMMARY);
        },
      }),
    );
    const started = controller.start();
    await vi.advanceTimersByTimeAsync(34_000);
    expect(controller.getState().status).toBe('synchronizing');
    await vi.advanceTimersByTimeAsync(2000);
    await started;
    expect(controller.getState().status).toBe('live');
    expect(transport.countOf('report.summary')).toBe(1);
    await controller.stop();
  });

  it('stays out of live when the page read fails for any other reason', async () => {
    const { store, controller } = make(happyScript({ 'task.list': fails('internal', 'sqlite: database is locked') }));
    await controller.start();
    expect(store.getState().tasks.error?.code).toBe('internal');
    expect(controller.getState().status).not.toBe('live');
    await controller.stop();
  });

  it('stays out of live when one of the counts fails, and says which one', async () => {
    const { transport, store, controller } = make(
      happyScript({
        'task.list': (params: Record<string, unknown>) =>
          params['filter'] === doneFilter()
            ? fails('internal', 'sqlite: database is locked')
            : listByFilter(params),
      }),
    );

    await controller.start();

    expect(transport.methods).toHaveLength(9);
    expect(controller.getState().status).not.toBe('live');
    expect(store.getState().summary.error?.message).toBe('sqlite: database is locked');
    // What did answer are still on screen; only the cards are unknown.
    expect(store.getState().tasks.data).toHaveLength(2);
    expect(store.getState().summary.data.report).toBeNull();

    await controller.stop();
  });
});

describe('refreshCounts and refreshPage', () => {
  it('a baseline never puts its older report or totals over a newer read of them (D307)', async () => {
    // Codex review round 3, finding 3: the baseline's report was read first
    // and applied last, after its totals, over a refresh that landed between.
    let generated = 'first';
    let hold = false;
    let releaseBlocked: ((value: unknown) => void) | null = null;
    const { store, controller } = make(
      happyScript({
        'report.summary': () => ({ ...SUMMARY, generated }),
        'task.list': (params: Record<string, unknown>) => {
          if (params['filter'] !== '@blocked') return listByFilter(params);
          // Only the baseline's own read is held; the refresh gets the new total.
          if (hold && releaseBlocked === null) return new Promise((resolve) => (releaseBlocked = resolve));
          return taskList([], { total: 6 });
        },
      }),
    );
    await controller.start();
    hold = true;
    generated = 'older';
    controller.resync('refresh');
    await vi.waitFor(() => expect(releaseBlocked).not.toBeNull());
    generated = 'newer';
    await refreshCounts(controller.client, store);
    releaseBlocked!(taskList([], { total: 5 }));
    await vi.waitFor(() => expect(controller.getState().status).toBe('live'));

    expect(store.getState().summary.data.report?.generated).toBe('newer');
    expect(store.getState().summary.data.blocked).toBe(6);
    expect(store.getState().summary.loading).toBe(false);
    await controller.stop();
  });

  it('drop an answer a newer read has superseded, rows or counts (D307)', async () => {
    // Two refreshes in flight answer out of order: the older answer must not
    // overwrite the newer one, or the counts and rows go back in time.
    const held: ((value: unknown) => void)[] = [];
    let reads = 0;
    const { store, controller } = make(
      happyScript({
        'report.summary': () => {
          reads += 1;
          if (reads === 1) return SUMMARY;
          return new Promise((resolve) => held.push(resolve));
        },
      }),
    );
    await controller.start();
    const older = refreshCounts(controller.client, store);
    const newer = refreshCounts(controller.client, store);
    await vi.waitFor(() => expect(held).toHaveLength(2));
    held[1]?.({ ...SUMMARY, generated: 'newer' });
    await newer;
    held[0]?.({ ...SUMMARY, generated: 'older' });
    await older;
    expect(store.getState().summary.data.report?.generated).toBe('newer');
    expect(store.getState().summary.loading).toBe(false);
  });
});
