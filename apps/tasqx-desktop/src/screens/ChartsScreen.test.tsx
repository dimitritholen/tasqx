import { cut } from './ChartViews';
import { act, screen, waitFor, within } from '@testing-library/react';

import { ago, atNoon, NOON } from '../test/dashboard';
import { SCRIPTED_CAPABILITIES } from '../test/capabilities';
import { baselineScript, live, mount, harness } from '../test/harness';
import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';

const ROWS = [
  taskRow({ short_id: 1, id: 'u1', title: 'Design the API', status: 'done', project: 'alpha', tags: ['api'], estimate: 'PT2H', created: ago(6), completed: ago(2) }),
  taskRow({ short_id: 2, id: 'u2', title: 'Build the API', status: 'active', project: 'alpha', tags: ['api'], depends_on: [1], created: ago(6), estimate: 'PT1H', tracked: 'PT90M' }),
  taskRow({ short_id: 3, id: 'u3', title: 'Ship the API', status: 'pending', project: 'alpha', depends_on: [2], created: ago(6) }),
  taskRow({ short_id: 4, id: 'u4', title: 'Write the docs', status: 'pending', project: 'beta', tags: ['docs'], created: ago(1) }),
];

const ev = (id: string, entity_id: string, did: { op: string; days: number; left: string }) => ({ id, entity: 'task', entity_id, op: did.op, payload: {}, ts: ago(did.days), actor: null, status_before: null, status_after: did.left });
const EVENTS = [
  ev('e0', 'u1', { op: 'add', days: 6, left: 'pending' }),
  ev('e0b', 'u2', { op: 'add', days: 6, left: 'pending' }),
  ev('e0c', 'u3', { op: 'add', days: 6, left: 'pending' }),
  ev('e4', 'u4', { op: 'add', days: 1, left: 'pending' }),
  ev('e3', 'u1', { op: 'done', days: 2, left: 'done' }),
  ev('e2', 'u2', { op: 'start', days: 3, left: 'active' }),
].reverse().sort((a, b) => b.ts.localeCompare(a.ts));

function script() {
  return baselineScript(taskList([]), {
    'task.list': (params: Record<string, unknown>) =>
      Array.isArray(params['fields']) && params['fields'].includes('depends_on') ? taskList(ROWS) : taskList([]),
    'event.list': { count: EVENTS.length, events: EVENTS },
    'task.get': (params: Record<string, unknown>) => taskDetail({ short_id: Number(params['ref']) }),
  });
}

describe('ChartsScreen', () => {
  atNoon();

  it('draws the dependency DAG from task.list with the dependency fields', async () => {
    const it = await live(script(), '#/charts?chart=dag');

    const svg = await screen.findByRole('group', { name: /Dependency graph: 2 tasks/ });
    // Done tasks are hidden until asked for; 2 -> 3 is the one open edge.
    expect(within(svg as unknown as HTMLElement).getAllByRole('button')).toHaveLength(2);
    const call = it.transport.calls.find((c) => c.method === 'task.list' && Array.isArray(c.params['fields']) && c.params['fields'].includes('depends_on'));
    expect(call?.params['fields']).toEqual(expect.arrayContaining(['id', 'short_id', 'depends_on']));

    await it.user.click(screen.getByLabelText('Include closed and proposed'));
    await screen.findByRole('group', { name: /Dependency graph: 3 tasks/ });
    expect(screen.getByRole('table', { name: 'Dependencies', hidden: true })).toBeInTheDocument();
  });

  it('an open blocker stays dashed on the longest chain, as the legend says', async () => {
    await live(script(), '#/charts?chart=dag');
    const svg = await screen.findByRole('group', { name: /Dependency graph: 2 tasks/ });
    const edge = svg.querySelector('.dag-edge')!;
    expect(edge).toHaveClass('dag-open');
    expect(edge).toHaveClass('dag-critical');
  });

  it('a label that does not fit ends in an ellipsis', () => {
    expect(cut('Write the guide', 15)).toBe('Write the guide');
    expect(cut('Write the guide', 11)).toBe('Write the…');
  });

  it('selects a task from a DAG node by keyboard', async () => {
    const it = await live(script(), '#/charts?chart=dag');
    const svg = await screen.findByRole('group', { name: /Dependency graph/ });
    const node = within(svg as unknown as HTMLElement).getByRole('button', { name: /Build the API/ });
    node.focus();
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(it.store.getRoute().sel).toBe(2));
  });

  it('draws the treemap with a data table fallback', async () => {
    const it = await live(script(), '#/charts?chart=treemap&done=1');

    expect(await screen.findByRole('img', { name: /Treemap: 4 tasks/ })).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Tasks by project and tag', hidden: true });
    expect(within(table).getAllByRole('row', { hidden: true })).toHaveLength(5);

    await it.user.selectOptions(screen.getByLabelText('Project'), screen.getByRole('option', { name: 'beta' }));
    expect(await screen.findByRole('img', { name: /Treemap: 1 tasks/ })).toBeInTheDocument();
  });

  it('opens on the flow: scope above done, with open work as the gap', async () => {
    const it = await live(script(), '#/charts');

    const chart = await screen.findByRole('slider', { name: /^Burn-up from .* to today: 1 done, 3 open$/ });
    const call = it.transport.calls.find((c) => c.method === 'event.list');
    expect(call?.params).toMatchObject({ entity: 'task', from: expect.any(String) });
    chart.focus();
    await it.user.keyboard('{ArrowLeft}{ArrowLeft}{ArrowLeft}');
    // Three days ago: nothing done since the first day, #2 just started, #1 and #3 waiting.
    expect(chart).toHaveAttribute('aria-valuetext', expect.stringMatching(/, scope 3, done 0, active 1, not running 2$/));
    const table = screen.getByRole('table', { name: 'Burn-up by day', hidden: true });
    expect(within(table).getAllByRole('row', { hidden: true })).toHaveLength(8 * 7 + 1);
    expect(within(table).getByRole('columnheader', { name: 'Open', hidden: true })).toBeInTheDocument();
    expect(screen.queryByText(/usable log|left out/)).toBeNull();
  });

  it('draws what it knows and says in one line how many tasks have no log to go by, or are gone', async () => {
    await live({ ...script(), 'event.list': { count: 0, events: [] } }, '#/charts');
    expect(await screen.findByRole('slider', { name: /^Burn-up .* 1 done, 3 open$/ })).toBeInTheDocument();
    expect(screen.getByText('4 tasks without a usable log count from their created and completed dates.')).toBeInTheDocument();
  });

  it('says that removed tasks are left out, also when nothing else is there to draw', async () => {
    const gone = [ev('g1', 'gone', { op: 'add', days: 3, left: 'pending' })];
    await live({ ...script(), 'task.list': taskList([]), 'event.list': { count: 1, events: gone } }, '#/charts');
    expect(await screen.findByText('No open or finished work in the last 8 weeks.')).toBeInTheDocument();
    expect(screen.getByText('1 removed task is left out.')).toBeInTheDocument();
  });

  it('draws no earlier day for a daemon that does not say what a change left a task as, and says why (D369)', async () => {
    const { params } = SCRIPTED_CAPABILITIES;
    const it = await live({ ...script(), 'core.capabilities': { ...SCRIPTED_CAPABILITIES, params: { ...params, 'event.list': ['limit', 'ref', 'entity', 'from'] } } }, '#/charts');
    expect(await screen.findByRole('alert')).toHaveTextContent('Update tasqx to see earlier days.');
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
    expect(it.transport.countOf('event.list')).toBe(0);
    expect(screen.getByRole('slider', { name: /^Done per day/ })).toBeInTheDocument();
  });

  it('says nothing of strength in the treemap of a daemon that gives no urgency scale (D369)', async () => {
    await live({ ...script(), 'core.capabilities': { ...SCRIPTED_CAPABILITIES, urgency_full: undefined } }, '#/charts?chart=treemap');
    await screen.findByRole('img', { name: /area is estimate$/ });
    expect(screen.queryByText(/The stronger the colour/)).toBeNull();
    expect([...document.querySelectorAll('.tree-leaf')].every((leaf) => leaf.getAttribute('opacity') === '1')).toBe(true);
  });

  it('the old address of the flow still opens it', async () => {
    await live(script(), '#/charts?chart=cfd');
    expect(await screen.findByRole('slider', { name: /^Burn-up/ })).toBeInTheDocument();
  });

  it('gives the figures of the same weeks, and a meter that says when an estimate is passed', async () => {
    await live(script(), '#/charts');
    expect(await screen.findByRole('group', { name: 'Median lead time' })).toHaveTextContent('4d');
    expect(screen.getByRole('group', { name: 'Active now' })).toHaveTextContent('1');
    expect(screen.getByRole('meter', { name: /#2 against its estimate/ })).toHaveAttribute('aria-valuetext', '1h 30m of 1h 0m, over the limit');
    // The store has neither, so the screen says so instead of drawing one.
    expect(screen.getByText(/A week goal and a limit on running tasks are not shown/)).toBeInTheDocument();
  });

  it('switches tabs with 1 to 4 and reads another range from the start of it', async () => {
    const it = await live(script(), '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    it.transport.clearCalls();
    await it.user.click(screen.getByRole('button', { name: '4 weeks' }));
    await waitFor(() => expect(it.transport.countOf('event.list')).toBe(1));
    expect(window.location.hash).toBe('#/charts?weeks=4');
    await it.user.keyboard('2');
    expect(await screen.findByRole('img', { name: /Treemap/ })).toBeInTheDocument();
  });

  it('a range draws only its own events: while they load, and when they do not come, it says so', async () => {
    let next: (() => unknown) | null = null;
    const base = script();
    const it = await live({ ...base, 'event.list': () => (next === null ? base['event.list'] : next()) }, '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    let fail: () => void = () => undefined;
    next = () => new Promise((done) => (fail = () => done(fails('internal', 'disk full'))));
    await it.user.click(screen.getByRole('button', { name: 'Quarter' }));

    expect(await screen.findByText('Reading the event log for 13 weeks…')).toBeInTheDocument();
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
    // The tasks are every range's, so what is counted from them stays, marked with its age.
    expect(screen.getByRole('group', { name: 'Median lead time' })).toHaveTextContent('4d');
    expect(screen.getByText(/^as of \d\d:\d\d · reading again$/)).toBeInTheDocument();

    await act(async () => fail());
    expect(await screen.findByRole('alert')).toHaveTextContent(/event\.list entity=task .* → internal: disk full/);
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
  });

  it('a range whose tasks do not come draws nothing of the range before it either', async () => {
    let down = false;
    const base = script();
    const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await live({ ...base, 'task.list': (params: Record<string, unknown>) => (down && params['limit'] === 10_000 ? fails('internal', 'disk full') : list(params)) }, '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    down = true;
    await it.user.click(screen.getByRole('button', { name: 'Quarter' }));
    // What failed is named, not the read before it that came through.
    expect(await screen.findByRole('alert')).toHaveTextContent(/task\.list .*→ internal: disk full/);
    expect(screen.getByRole('alert')).not.toHaveTextContent('event.list');
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
  });

  it('what was finished ends at now in the figures and the calendar too', async () => {
    const ahead = taskRow({ short_id: 9, id: 'u9', status: 'done', created: ago(1), completed: new Date(Date.now() + 60_000).toISOString() });
    await live({ ...script(), 'task.list': taskList([...ROWS, ahead]) }, '#/charts');
    expect(await screen.findByRole('group', { name: 'Median lead time' })).toHaveTextContent('4d');
    expect(screen.getByRole('group', { name: 'Done per week' })).toHaveTextContent('0.1');
    expect(screen.getByRole('slider', { name: /^Done per day/ })).toHaveAccessibleName(/1/);
    const weeks = screen.getByRole('table', { name: 'Done and lead time by week', hidden: true });
    expect(within(weeks).getAllByRole('row', { hidden: true })[1]).toHaveTextContent(/14d 0h$/);
  });

  it('time stops with the connection: a meter cannot pass its limit offline', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'], now: NOON });
    try {
      const near = taskRow({ short_id: 2, id: 'u2', status: 'active', created: ago(6), active_since: ago(0), estimate: 'PT1H', tracked: 'PT50M' });
      const it = await live({ ...script(), 'task.list': taskList([near]) }, '#/charts');
      const meter = () => screen.getByRole('meter', { name: /#2 against its estimate/ }).getAttribute('aria-valuetext');
      await waitFor(() => expect(meter()).toBe('50m of 1h 0m'));
      await act(async () => void vi.advanceTimersByTime(5 * 60_000));
      expect(meter()).toBe('55m of 1h 0m');
      await act(async () => {
        await it.controller.stop();
      });
      await act(async () => void vi.advanceTimersByTime(60 * 60_000));
      // As it was when it was read, which is the time the screen then gives.
      expect(meter()).toBe('50m of 1h 0m');
      expect(screen.getByText(/^as of \d\d:\d\d$/)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('follows the daemon: an event re-reads the tasks and the history once (task 159)', async () => {
    const it = await live(script(), '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    it.transport.clearCalls();
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'done', short_id: 3, _rev: 9 });
      it.transport.pushEvent({ entity: 'task', op: 'done', short_id: 4, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(it.transport.countOf('event.list')).toBe(1);
    expect(it.transport.calls.filter((c) => c.method === 'task.list' && c.params['limit'] === 10_000)).toHaveLength(1);
  });

  it('a history that will not load says what was asked and why, and the rest of the screen stays', async () => {
    // Its figures too: they come from the tasks.
    await live({ ...script(), 'event.list': fails('internal', 'disk full') }, '#/charts');
    expect(await screen.findByRole('alert')).toHaveTextContent(/event\.list entity=task from=.* → internal: disk full/);
    expect(screen.getByRole('region', { name: 'Time against estimate' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Active now' })).toHaveTextContent('1');
  });

  it('one day of history has figures and no chart: it says so and offers the quarter', async () => {
    const it = await live(
      { ...script(), 'task.list': taskList([taskRow({ short_id: 1, status: 'active', created: new Date().toISOString() })]), 'event.list': { count: 0, events: [] } },
      '#/charts',
    );
    expect(await screen.findByText(/One day of history in these 8 weeks/)).toBeInTheDocument();
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
    expect(screen.getByText(/open 1: 1 active, 0 not running/)).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Active now' })).toHaveTextContent('1');
    await it.user.click(screen.getByRole('button', { name: 'Show the quarter' }));
    await waitFor(() => expect(window.location.hash).toBe('#/charts?weeks=13'));
    expect(screen.queryByRole('button', { name: 'Show the quarter' })).toBeNull();
  });

  it('a history that was cut is not drawn at all, and says why', async () => {
    const full = Array.from({ length: 10_000 }, () => EVENTS[0]);
    await live({ ...script(), 'event.list': { count: full.length, events: full } }, '#/charts');
    expect(await screen.findByText(/No burn-up: these 8 weeks hold more than the 10,000 changes/)).toBeInTheDocument();
    expect(screen.queryByRole('slider', { name: /^Burn-up/ })).toBeNull();
    expect(screen.getByRole('group', { name: 'Done per week' })).toBeInTheDocument();
  });

  it('a project’s flow says it is the tasks now in it, and a project named like the absence of one is its own', async () => {
    const rows = [
      taskRow({ short_id: 1, id: 'u1', title: 'Nowhere', project: null, created: ago(6) }),
      taskRow({ short_id: 2, id: 'u2', title: 'Somewhere', project: 'no project', created: ago(6) }),
      taskRow({ short_id: 3, id: 'u3', title: 'All', project: 'all', created: ago(6) }),
      taskRow({ short_id: 4, id: 'u4', title: 'Tricky', project: '(no project)', created: ago(6) }),
    ];
    const it = await live({ ...script(), 'task.list': taskList(rows) }, '#/charts');
    const pick = screen.getByLabelText('Project');
    await waitFor(() => expect(within(pick).getAllByRole('option')).toHaveLength(5));
    const names = within(pick).getAllByRole('option').map((option) => option.textContent);
    expect(new Set(names).size).toBe(5);
    for (const option of within(pick).getAllByRole('option', { name: /no project|^all$/ })) {
      await it.user.selectOptions(pick, option);
      await waitFor(() => expect(screen.getByRole('slider', { name: /^Burn-up/ })).toHaveAccessibleName(/0 done, 1 open$/));
    }
    expect(screen.getByRole('region', { name: 'Burn-up' })).toHaveTextContent(/the tasks now in/);
  });

  it('gives every trend its values in a table, by day and by week', async () => {
    await live(script(), '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    const weeks = screen.getByRole('table', { name: 'Done and lead time by week', hidden: true });
    expect(within(weeks).getAllByRole('row', { hidden: true })).toHaveLength(9);
    expect(within(weeks).getAllByRole('row', { hidden: true })[1]).toHaveTextContent(/14d 0h$/);
    const days = screen.getByRole('table', { name: 'Done per day, a week a row', hidden: true });
    const heads = within(days).getAllByRole('columnheader', { hidden: true }).map((head) => head.textContent);
    expect(heads).toEqual(['Week from', 'Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa', 'Su', 'Week']);
    const shapes = [...document.querySelectorAll('.figure-tile .spark')].map((spark) => spark.getAttribute('data-shape'));
    expect(shapes).toEqual(['columns', 'points', 'steps']);
  });

  it('the charts are tabs: one Tab stop, the arrows walk them, and the panel is the chosen one’s', async () => {
    const it = await live(script(), '#/charts');
    await screen.findByRole('slider', { name: /^Burn-up/ });
    const tab = (name: RegExp) => screen.getByRole('tab', { name });
    expect(tab(/^Flow/)).toHaveAttribute('aria-selected', 'true');
    expect(screen.getAllByRole('tab').filter((one) => one.tabIndex === 0)).toEqual([tab(/^Flow/)]);
    act(() => tab(/^Flow/).focus());
    await it.user.keyboard('{ArrowLeft}');
    await waitFor(() => expect(tab(/^Shape/)).toHaveAttribute('aria-selected', 'true'));
    expect(tab(/^Shape/)).toHaveFocus();
    expect(screen.getByRole('tabpanel')).toHaveAccessibleName(/^Shape/);
    await it.user.keyboard('{Home}');
    await waitFor(() => expect(tab(/^Dependencies/)).toHaveAttribute('aria-selected', 'true'));
  });

  it('says what is missing instead of drawing an empty chart', async () => {
    await live(
      baselineScript(taskList([]), { 'task.list': taskList([]), 'event.list': { count: 0, events: [] } }),
      '#/charts?chart=dag',
    );
    expect(await screen.findByText('No dependencies')).toBeInTheDocument();
  });

  it('says it is not connected while the daemon is away', () => {
    mount(harness(script(), '#/charts'));
    expect(screen.getAllByRole('status').some((n) => n.textContent?.includes('Not connected'))).toBe(true);
  });

  it('opens the Sky mode and falls back to the task table where there is no WebGL', async () => {
    await live(script(), '#/charts?chart=sky');

    expect(await screen.findByText('3D view unavailable')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Tasks', hidden: true });
    // The done task is hidden until asked for.
    expect(within(table).getAllByRole('row', { hidden: true })).toHaveLength(4);
  });
});
