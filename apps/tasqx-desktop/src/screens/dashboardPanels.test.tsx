import { act, screen, waitFor, within } from '@testing-library/react';

import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { atNoon, card, event, isTail, PAGE, panel, panelled, tail } from '../test/dashboard';
import { baselineScript, live } from '../test/harness';
import { fails, taskList, taskRow } from '../test/scripted';

describe('DashboardScreen', () => {
  atNoon();

  it('shows eight rows of the queue and a link to the rest', async () => {
    const rows = Array.from({ length: 49 }, (_, at) => taskRow({ short_id: at + 1 }));
    const it = await live(baselineScript(taskList(rows)));
    const grid = screen.getByRole('grid', { name: 'Working set' });
    expect(grid.querySelectorAll('[data-short-id]')).toHaveLength(8);
    expect(screen.getByText('by urgency')).toBeInTheDocument();
    await it.user.click(screen.getByRole('link', { name: 'All 49 tasks →' }));
    await waitFor(() => expect(window.location.hash).toBe('#/tasks'));
  });

  it('a chart that has focus puts its arrows in the key strip, and takes them away again', async () => {
    const it = await live(panelled());
    const chart = await within(panel('Done per day')).findByRole('slider');
    const strip = screen.getByTestId('key-strip');
    expect(strip).not.toHaveTextContent('day');
    act(() => chart.focus());
    expect(strip).toHaveTextContent('←/→day');
    await it.user.tab();
    expect(strip).not.toHaveTextContent('←/→day');
  });

  it('opens the Open tile on every open task it counted, running and blocked ones included', async () => {
    const it = await live(panelled());
    await it.user.click(card('Open'));
    await waitFor(() => expect(it.store.getRoute().filter).toBe('status:pending or status:active or status:backlog'));
  });

  it('splits each project into unblocked and blocked, and marks its late tasks', async () => {
    await live(panelled());
    const row = await within(panel('Projects')).findByRole('link', { name: /^api/ });
    expect(row).toHaveAccessibleName('api: 2 open tasks, 1 blocked, 1 late');
    expect(within(panel('Projects')).getAllByRole('link')[0]).toBe(row);
  });

  it('draws what was done per day, with an average over the finished days only', async () => {
    const it = await live(panelled());
    const chart = await within(panel('Done per day')).findByRole('slider');
    expect(chart).toHaveAccessibleName('Done per day over 14 days, average 0.2 before today, 0 today');
    chart.focus();
    await it.user.keyboard('{ArrowLeft}{ArrowLeft}');
    expect(chart).toHaveAttribute('aria-valuetext', expect.stringMatching(/^\w{3} \d+ \w{3}.*, done 2$/));
    const table = within(panel('Done per day')).getByRole('table', { name: 'Done per day', hidden: true });
    const rows = within(table).getAllByRole('row', { hidden: true });
    expect(rows).toHaveLength(16);
    expect(rows.at(-1)).toHaveTextContent('Average before today0.2');
  });

  it('reads the last twenty events once it is live, as sentences', async () => {
    const events = [event('e2', 'done', { short_id: 4 }), event('e1', 'note.add', { short_id: 6 })];
    events[1]!.entity = 'note';
    const it = await live(baselineScript(PAGE, { 'event.list': tail(events) }));

    await waitFor(() => expect(within(panel('Activity')).getAllByRole('listitem')).toHaveLength(2));
    expect(it.transport.calls.filter((call) => call.method === 'event.list' && isTail(call.params))).toHaveLength(1);
    const items = within(panel('Activity')).getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('Done #4');
    expect(items[1]).toHaveTextContent('Captured note #6');
  });

  it('names an event by a loaded row without asking for it', async () => {
    const rows = taskList([taskRow({ short_id: 51, id: 'row-uuid-51' })], { total: 1 });
    const matched = { ...event('e3', 'start', null), entity_id: 'row-uuid-51' };
    const it = await live(baselineScript(rows, { 'event.list': tail([matched]) }));

    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Started #51'));
    expect(it.transport.countOf('task.get')).toBe(0);
  });

  it('asks once for the short id of a task that is on no page, and never shows its uuid (task 104)', async () => {
    const far = { ...event('e4', 'done', null), entity_id: '019b4075-0000-7000-8000-000000000000' };
    const gone = { ...event('e5', 'cancel', null), entity_id: '019b4076-0000-7000-8000-000000000000' };
    const it = await live(
      baselineScript(PAGE, {
        'event.list': tail([far, { ...far, id: 'e6', op: 'start' }, gone]),
        'task.get': (params: Record<string, unknown>) => (params['ref'] === far.entity_id ? taskRow({ short_id: 60 }) : fails('not_found', 'no such task')),
      }),
    );

    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Done #60'));
    expect(panel('Activity')).toHaveTextContent('Started #60');
    expect(panel('Activity')).toHaveTextContent('Cancelled a removed task');
    expect(panel('Activity')).not.toHaveTextContent('019b');
    expect(it.transport.countOf('task.get')).toBe(2);
  });

  it('says so when a task could not be named, and asks again next time', async () => {
    const it = await live(baselineScript(PAGE, { 'event.list': tail([event('e7', 'done', null)]), 'task.get': fails('internal', 'busy') }));
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Done a task (its number could not be read)'));
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'annotation.add', short_id: 1, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(it.transport.countOf('task.get')).toBe(2);
  });

  it('an import is one line that opens on what came in', async () => {
    const imports = Array.from({ length: 19 }, (_, at) => event(`i${at}`, 'import', { short_id: 530 - at }));
    const it = await live(baselineScript(PAGE, { 'event.list': tail([event('e8', 'done', { short_id: 4 }), ...imports]) }));
    const group = await within(panel('Activity')).findByText('Imported at least 19 tasks');
    expect(within(panel('Activity')).getAllByRole('listitem')).toHaveLength(2);
    await it.user.click(group);
    expect(panel('Activity')).toHaveTextContent('#530, #529');
  });

  it('one step on several tasks is one line, and so is the undo of it', async () => {
    const step = (op: string, at: number, id: number) => ({ ...event(`${op}${id}`, op, { short_id: id }), entity_id: `t${id}`, step: at });
    const events = [...[7, 6, 5].map((id) => step('undo', 9, id)), step('done', 8, 7), step('done', 8, 6), step('stop', 7, 7)];
    const it = await live(baselineScript(PAGE, { 'event.list': tail(events), 'task.get': (params: Record<string, unknown>) => taskRow({ short_id: Number(String(params['ref']).slice(1)) }) }));
    await waitFor(() => expect(within(panel('Activity')).getAllByRole('listitem')).toHaveLength(3));
    const lines = within(panel('Activity')).getAllByRole('listitem');
    await waitFor(() => expect(lines[0]).toHaveTextContent('Undid a change to #7 and 2 more tasks'));
    expect(lines[1]).toHaveTextContent('Done #7 and 1 more task');
    expect(lines[2]).toHaveTextContent('Stopped #7');
    expect(it.transport.countOf('task.bulk')).toBe(0);
  });

  it('says so rather than showing an empty activity list', async () => {
    await live(baselineScript(PAGE));
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Nothing yet.'));
  });

  it('a panel that fails says what was asked and why, and leaves the others standing', async () => {
    let broken = true;
    const it = await live(
      panelled({ 'event.list': (params: Record<string, unknown>) => (isTail(params) && broken ? fails('internal', 'disk full') : tail([])(params)) }),
    );

    const alert = await within(panel('Activity')).findByRole('alert');
    expect(alert).toHaveTextContent('event.list limit=20 → internal: disk full');
    expect(await within(panel('Projects')).findByRole('link', { name: /^api/ })).toBeInTheDocument();
    broken = false;
    await it.user.click(within(alert).getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Nothing yet.'));
  });

  it('a history that fails takes its trend only: the panels that did load stay', async () => {
    await live(panelled({ 'event.list': (params: Record<string, unknown>) => (isTail(params) ? { count: 0, events: [] } : fails('internal', 'disk full')) }));

    expect(await within(panel('Projects')).findByRole('link', { name: /^api/ })).toBeInTheDocument();
    expect(panel('Done per day')).not.toHaveTextContent('Could not load');
    expect(await screen.findByText('history did not load')).toBeInTheDocument();
  });

  it('follows the daemon: an event re-reads the panels and the activity, once per burst (task 159)', async () => {
    const it = await live(panelled());
    await within(panel('Projects')).findByRole('link', { name: /^api/ });
    it.transport.clearCalls();
    await act(async () => {
      for (const op of ['done', 'modify', 'done']) it.transport.pushEvent({ entity: 'task', op, short_id: 1, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    const lists = it.transport.calls.filter((call) => call.method === 'task.list' && call.params['limit'] === 10_000);
    expect(lists).toHaveLength(1);
    expect(it.transport.calls.filter((call) => call.method === 'event.list' && isTail(call.params))).toHaveLength(1);
  });

  it('an annotation reaches the activity only: no chart is drawn from one', async () => {
    const it = await live(panelled());
    await within(panel('Projects')).findByRole('link', { name: /^api/ });
    it.transport.clearCalls();
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'annotation.add', short_id: 1, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(it.transport.calls.filter((call) => call.params['limit'] === 10_000)).toHaveLength(0);
    expect(it.transport.countOf('event.list')).toBe(1);
  });

  it('an empty store gets first steps, not six zeros', async () => {
    const it = await live(baselineScript(taskList([], { store_empty: true })));
    expect(screen.getByRole('heading', { name: 'Nothing to track yet' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Open$/ })).toBeNull();
    await it.user.keyboard('n');
    await waitFor(() => expect(window.location.hash).toBe('#/tasks'));
  });

  it('shows the working set itself, never the page the Tasks screen was on', async () => {
    const it = await live(baselineScript(PAGE));

    expect(screen.getByRole('grid', { name: 'Working set' })).toBeInTheDocument();
    expect(it.transport.calls[2]?.params).toMatchObject({ filter: '@working', offset: 0 });
  });
});
