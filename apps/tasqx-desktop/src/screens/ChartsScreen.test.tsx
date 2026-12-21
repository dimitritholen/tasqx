import { screenKeys } from '../shell/ShellParts';
import { cut } from './ChartViews';
import { act, screen, waitFor, within } from '@testing-library/react';

import { baselineScript, live, mount, harness } from '../test/harness';
import { REFRESH_DEBOUNCE_MS } from '../state/events';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';

const NOON = new Date().setHours(12, 0, 0, 0);
const ago = (days: number) => new Date(NOON - days * 86_400_000).toISOString();

const ROWS = [
  taskRow({ short_id: 1, id: 'u1', title: 'Design the API', status: 'done', project: 'alpha', tags: ['api'], estimate: 'PT2H', created: ago(6), completed: ago(2) }),
  taskRow({ short_id: 2, id: 'u2', title: 'Build the API', status: 'active', project: 'alpha', tags: ['api'], depends_on: [1], created: ago(6), estimate: 'PT1H', tracked: 'PT90M' }),
  taskRow({ short_id: 3, id: 'u3', title: 'Ship the API', status: 'pending', project: 'alpha', depends_on: [2], created: ago(6) }),
  taskRow({ short_id: 4, id: 'u4', title: 'Write the docs', status: 'pending', project: 'beta', tags: ['docs'], created: ago(1) }),
];

const ev = (id: string, entity_id: string, op: string, days: number, payload = {}) => ({ id, entity: 'task', entity_id, op, payload, ts: ago(days), actor: null });
const EVENTS = [
  ev('e4', 'u4', 'add', 1, { status: 'pending' }),
  ev('e3', 'u1', 'done', 2, { from: 'pending' }),
  ev('e2', 'u2', 'start', 3),
];

function script() {
  return baselineScript(taskList([]), {
    'task.list': (params: Record<string, unknown>) =>
      Array.isArray(params['fields']) && params['fields'].includes('depends_on') ? taskList(ROWS) : taskList([]),
    'event.list': { count: EVENTS.length, events: EVENTS },
    'task.get': (params: Record<string, unknown>) => taskDetail({ short_id: Number(params['ref']) }),
  });
}

describe('ChartsScreen', () => {
  it('draws the dependency DAG from task.list with the dependency fields', async () => {
    const it = await live(script(), '#/charts?chart=dag');

    const svg = await screen.findByRole('group', { name: /Dependency graph: 2 tasks/ });
    // Done tasks are hidden until asked for; 2 -> 3 is the one open edge.
    expect(within(svg as unknown as HTMLElement).getAllByRole('button')).toHaveLength(2);
    const call = it.transport.calls.find((c) => c.method === 'task.list' && Array.isArray(c.params['fields']) && c.params['fields'].includes('depends_on'));
    expect(call?.params['fields']).toEqual(expect.arrayContaining(['id', 'short_id', 'depends_on']));

    await it.user.click(screen.getByLabelText('Include done'));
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

    await it.user.selectOptions(screen.getByLabelText('Project'), 'beta');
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
    expect(chart).toHaveAttribute('aria-valuetext', expect.stringMatching(/, scope 3, done 0, active 1, waiting 2$/));
    const table = screen.getByRole('table', { name: 'Burn-up by day', hidden: true });
    expect(within(table).getAllByRole('row', { hidden: true })).toHaveLength(8 * 7 + 1);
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
    await live({ ...script(), 'event.list': fails('internal', 'disk full') }, '#/charts');
    expect(await screen.findByRole('alert')).toHaveTextContent(/event\.list entity=task from=.* → internal: disk full/);
    expect(screen.getByRole('region', { name: 'Time against estimate' })).toBeInTheDocument();
  });

  it('one day of history is not a flow: it offers the quarter, then says why not', async () => {
    const it = await live(
      { ...script(), 'task.list': taskList([taskRow({ short_id: 1, created: new Date().toISOString() })]), 'event.list': { count: 0, events: [] } },
      '#/charts',
    );
    expect(await screen.findByText('Not enough history to draw a flow')).toBeInTheDocument();
    await it.user.click(screen.getByRole('button', { name: 'Show the quarter' }));
    await waitFor(() => expect(window.location.hash).toBe('#/charts?weeks=13'));
    expect(screen.queryByRole('button', { name: 'Show the quarter' })).toBeNull();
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

  it('the strip offers the day keys only where a chart has days', () => {
    const labels = (flow: boolean) => screenKeys('charts', flow).map((key) => key.label);
    expect(labels(true)).toContain('day');
    expect(labels(false)).not.toContain('day');
  });

  it('opens the Sky mode and falls back to the task table where there is no WebGL', async () => {
    await live(script(), '#/charts?chart=sky');

    expect(await screen.findByText('3D view unavailable')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Tasks', hidden: true });
    // The done task is hidden until asked for.
    expect(within(table).getAllByRole('row', { hidden: true })).toHaveLength(4);
  });
});
