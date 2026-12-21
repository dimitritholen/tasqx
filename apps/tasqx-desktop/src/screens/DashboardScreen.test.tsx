import { act, cleanup, screen, waitFor, within } from '@testing-library/react';

import type { EventRow } from '../api/types';
import { baselineScript, COMPLETED_TOTAL, harness, live, mount, SUMMARY } from '../test/harness';
import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { doneFilter } from '../state/days';
import type { Script } from '../test/scripted';
import { fails, project, taskList, taskRow } from '../test/scripted';

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });

/** The open tasks the tiles and panels are drawn from. */
const NOON = new Date().setHours(12, 0, 0, 0);
const ago = (days: number) => new Date(NOON - days * 86_400_000).toISOString();
const OPEN_ROWS = [
  taskRow({ short_id: 1, project: 'api', due: ago(3), title: 'Renew the certificate', created: ago(30) }),
  taskRow({ short_id: 2, project: 'api', blocked: true, urgency: 3, title: 'Write the guide', created: ago(30) }),
  taskRow({ short_id: 3, project: 'web', status: 'active', active_since: ago(1), title: 'Ship the page', created: ago(30) }),
];
const FINISHED = [
  taskRow({ short_id: 8, status: 'done', completed: ago(2), created: ago(30) }),
  taskRow({ short_id: 9, status: 'done', completed: ago(2), created: ago(30) }),
  taskRow({ short_id: 7, status: 'done', completed: ago(9), created: ago(30) }),
];

const DONE = 'Done, last 7 days';
/** The events that made FINISHED what it is. */
const HISTORY = FINISHED.map((row, at) => ({ ...event(`h${at}`, 'done', { from: 'pending' }), entity_id: row.id, ts: row.completed! }));

function event(id: string, op: string, payload: Record<string, unknown> | null): EventRow {
  return { id, entity: 'task', entity_id: `uuid-${id}`, op, payload, ts: '2026-09-19T08:00:00.000Z', actor: null };
}

/** `event.list` answers the panel's tail and the tiles' history apart. */
const isTail = (params: Record<string, unknown>) => params['limit'] === 20;
const tail = (events: EventRow[]) => (params: Record<string, unknown>) =>
  isTail(params) ? { count: events.length, events } : { count: HISTORY.length, events: HISTORY };

/** The baseline, with the dashboard's own set answered from the rows above. */
function panelled(overrides: Script = {}, rows = [...OPEN_ROWS, ...FINISHED]): Script {
  const base = baselineScript(PAGE, { 'event.list': tail([]), ...overrides });
  const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
  return {
    ...base,
    'task.list': (params: Record<string, unknown>) => {
      if (params['limit'] !== 10_000) return list(params);
      return taskList(rows);
    },
  };
}

function card(name: string): HTMLElement {
  return screen.getByRole('button', { name: new RegExp(`${name}(, trend approximate)?$`) });
}

const panel = (name: string) => screen.getByRole('region', { name });

describe('DashboardScreen', () => {
  it('counts the six cards from the summary until its own set is in, and past the read limit', async () => {
    await live(panelled({}, []));
    cleanup();
    const cut = panelled();
    await live({
      ...cut,
      'task.list': (params: Record<string, unknown>) =>
        params['limit'] === 10_000
          ? taskList(OPEN_ROWS, { next_offset: 10_000, total: 12_000 })
          : (cut['task.list'] as (params: Record<string, unknown>) => unknown)(params),
    });

    // pending 7 + backlog 3 + active 1 (D328); overdue 2 + 0 + 1.
    await waitFor(() => expect(card('Open')).toHaveTextContent('too many tasks for a trend'));
    expect(card('Open')).toHaveTextContent('11');
    expect(card('Running')).toHaveTextContent('1');
    expect(card('Overdue')).toHaveTextContent('3');
    expect(card('Blocked')).toHaveTextContent('2');
    // D238: proposals are counted apart from open work, off the same summary.
    expect(card('Triage')).toHaveTextContent('4');
    expect(card(DONE)).toHaveTextContent(String(COMPLETED_TOTAL));
    // Nothing is counted from the part of the tasks that fitted.
    expect(document.querySelector('.spark')).toBeNull();
    expect(panel('Projects')).toHaveTextContent('too many to count here');
    expect(panel('Done per day')).toHaveTextContent('too many to count here');
  });

  it('draws no trend from a history that was cut, and says so', async () => {
    const full = Array.from({ length: 10_000 }, () => HISTORY[0]);
    await live(panelled({ 'event.list': (params: Record<string, unknown>) => (isTail(params) ? { count: 0, events: [] } : { count: full.length, events: full }) }));
    await waitFor(() => expect(card('Open')).toHaveTextContent('too many changes for a trend'));
    expect(card('Open').querySelector('.spark')).toBeNull();
    expect(card(DONE).querySelector('.spark')).not.toBeNull();
  });

  it('opens the completed tile on the same window it counted', async () => {
    const it = await live(baselineScript(PAGE));

    await it.user.click(card(DONE));

    await waitFor(() => expect(it.store.getRoute().filter).toBe(doneFilter()));
    expect(screen.getByRole('combobox', { name: 'Saved view' })).toHaveDisplayValue(DONE);
  });

  it('walks from a card into Tasks on that filter', async () => {
    const it = await live(baselineScript(PAGE));
    it.transport.clearCalls();

    await it.user.click(card('Blocked'));

    await waitFor(() => expect(window.location.hash).toBe('#/tasks?filter=%40blocked'));
    expect(screen.getByRole('heading', { name: 'Tasks', level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(it.store.getRoute().filter).toBe('@blocked'));
    expect(it.transport.calls.some((call) => call.method === 'task.list')).toBe(true);
  });

  it('skeletons the cards while the summary is in flight', () => {
    const it = harness(baselineScript(PAGE));
    it.store.startLoading('summary');
    mount(it);

    expect(card('Open')).toHaveAttribute('aria-busy', 'true');
    expect(card('Open').querySelectorAll('.skeleton')).toHaveLength(1);
  });

  it('says under each figure which task it is about, and what changed', async () => {
    await live(panelled());

    await waitFor(() => expect(card('Running')).toHaveAccessibleDescription(/#3 · 1d.*Ship the page/));
    expect(card('Overdue')).toHaveAccessibleDescription(/#1 · 3d.*Renew the certificate/);
    expect(card('Blocked')).toHaveAccessibleDescription(/#2.*Write the guide/);
    // Two in the last seven days, one in the seven before.
    expect(card(DONE)).toHaveAccessibleDescription(/^\+1 vs 7 days before/);
    // Three are open now; the three finished since were open too, 14 days back.
    expect(card('Open')).toHaveAccessibleDescription(/^−3 in 14 days.*from 3 to 6 a day$/);
  });

  it('draws open work as steps and finished work as columns, and nothing where no history is kept', async () => {
    await live(panelled());

    await waitFor(() => expect(card('Open').querySelector('.spark')).toHaveAttribute('data-shape', 'steps'));
    expect(card(DONE).querySelector('.spark')).toHaveAttribute('data-shape', 'columns');
    for (const name of ['Overdue', 'Blocked']) expect(card(name).querySelector('.spark')).toBeNull();
    expect(document.body).not.toHaveTextContent('no daily history');
  });

  it('a date due today is late nowhere: not in the count, the caption or the project bar', async () => {
    const today = `${new Date().toISOString().slice(0, 10)}T00:00:00Z`;
    await live(panelled({}, [taskRow({ short_id: 1, project: 'api', due: today, created: ago(30) })]));

    expect(await within(panel('Projects')).findByRole('link', { name: 'api: 1 open task, 0 blocked, 0 late' })).toBeInTheDocument();
    expect(card('Overdue')).toHaveTextContent(/^0Overduenone$/);
  });

  it('a completion dated ahead of this clock is not done yet: later today or later on, in no tile and on no day', async () => {
    const ahead = [new Date(Date.now() + 60_000).toISOString(), ago(-2)].map((completed, at) => taskRow({ short_id: 30 + at, status: 'done', created: ago(30), completed }));
    const it = await live(panelled({}, [...OPEN_ROWS, ...FINISHED, ...ahead]));
    await within(panel('Projects')).findByRole('link', { name: /^api/ });
    expect(card(DONE)).toHaveTextContent(/^2Done/);
    expect(panel('Done per day')).toHaveTextContent('2 in the last 7 days');
    expect(within(panel('Done per day')).getByRole('slider')).toHaveAccessibleName(/, 0 today$/);
    // The list behind the tile asks up to now as well.
    await it.user.click(card(DONE));
    await waitFor(() => expect(it.store.getRoute().filter).toMatch(/ completed\.before:now$/));
  });

  it('says how late a date is from the end of its day, like the row does', async () => {
    const due = `${new Date(NOON - 2 * 86_400_000).toISOString().slice(0, 10)}T00:00:00Z`;
    const over = Date.now() - Date.parse(due) - 86_400_000;
    await live(panelled({}, [taskRow({ short_id: 1, due, created: ago(30) })]));
    const said = over >= 86_400_000 ? `${Math.floor(over / 86_400_000)}d` : `${Math.floor(over / 3_600_000)}h`;
    await waitFor(() => expect(card('Overdue')).toHaveAccessibleDescription(new RegExp(`#1 · ${said}`)));
  });

  it('a project with quotes in its name opens on a filter the daemon reads', async () => {
    const name = 'ops "west" \\ eu';
    await live(panelled({}, [taskRow({ short_id: 1, project: name, created: ago(30) })]));
    const link = await within(panel('Projects')).findByRole('link', { name: /^ops/ });
    const filter = new URLSearchParams(link.getAttribute('href')!.split('?')[1]).get('filter');
    expect(filter).toBe('project:"ops \\"west\\" \\\\ eu" (status:pending or status:active or status:backlog)');
  });

  it('blocked is what @blocked lists: a proposal that waits for a task is in no count of it', async () => {
    const proposal = taskRow({ short_id: 40, project: 'api', status: 'triage', blocked: true, urgency: 20, title: 'Maybe later' });
    await live(panelled({}, [...OPEN_ROWS, proposal]));
    await within(panel('Projects')).findByRole('link', { name: /^api: 2 open tasks, 1 blocked/ });
    expect(card('Blocked')).toHaveTextContent(/^1Blocked#2Write the guide$/);
    expect(screen.getByRole('link', { name: 'Saved view Blocked, 1 tasks' })).toBeInTheDocument();
  });

  it('names the blocked task that matters most, not the oldest number', async () => {
    const waiting = [taskRow({ short_id: 4, blocked: true, urgency: 2 }), taskRow({ short_id: 9, blocked: true, urgency: 11, title: 'Move the store' })];
    await live(panelled({}, waiting));
    await waitFor(() => expect(card('Blocked')).toHaveAccessibleDescription(/#9.*Move the store/));
  });

  it('the header, the sidebar and the tiles are counted from the set the panels are drawn from', async () => {
    const it = await live(panelled());
    await within(panel('Projects')).findByRole('link', { name: /^api/ });
    expect(card('Open')).toHaveTextContent('3');
    expect(document.querySelector('header')).toHaveTextContent('3 open');
    const nav = screen.getByRole('navigation', { name: 'Screens' });
    expect(within(nav).getByRole('link', { name: 'Dashboard, 1 overdue' })).toBeInTheDocument();
    // The Tasks link opens the working set, so that is what stands beside it: #2 is blocked.
    expect(within(nav).getByRole('link', { name: 'Tasks, 2 to work on' })).toBeInTheDocument();
    expect(it.store.getState().summary.data.report).not.toBeNull();
  });

  it('keeps the whole set it had while a newer one is on its way, and marks it when that one fails', async () => {
    let answer: ((rows: unknown) => void) | null = null;
    let down = false;
    let rows = [...OPEN_ROWS, ...FINISHED];
    const base = panelled();
    const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await live({
      ...base,
      'task.list': (params: Record<string, unknown>) =>
        params['limit'] !== 10_000 ? list(params) : answer === null ? taskList(rows) : new Promise((done) => (answer = () => done(taskList(rows)))),
      'event.list': (params: Record<string, unknown>) => (!isTail(params) && down ? fails('internal', 'disk full') : tail([])(params)),
    });
    await within(panel('Projects')).findByRole('link', { name: /^api: 2/ });
    const push = async () => {
      await act(async () => {
        it.transport.pushEvent({ entity: 'task', op: 'done', short_id: 2, _rev: 9 });
        await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
      });
    };

    answer = () => undefined;
    rows = OPEN_ROWS.slice(0, 1);
    await push();
    // The event read has answered; the tasks have not, so nothing moved.
    expect(card('Open')).toHaveTextContent('3');
    expect(within(panel('Projects')).getByRole('link', { name: /^api: 2/ })).toBeInTheDocument();
    await act(async () => answer!(null));
    await waitFor(() => expect(card('Open')).toHaveTextContent('1'));
    expect(within(panel('Projects')).getByRole('link', { name: /^api: 1/ })).toBeInTheDocument();

    answer = null;
    down = true;
    rows = OPEN_ROWS;
    await push();
    expect(card('Open')).toHaveTextContent('1');
    expect(screen.getByText(/Could not refresh: internal\. Shown as it was at \d\d:\d\d/)).toBeInTheDocument();
  });

  /** The dashboard with its next set held back until `release`, answered from `rows` as they are then. */
  async function heldBack() {
    const world = { rows: [...OPEN_ROWS, ...FINISHED], hold: false, release: () => {} };
    const base = panelled();
    const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await live({
      ...base,
      'task.list': (params: Record<string, unknown>) => {
        if (params['limit'] !== 10_000) return list(params);
        return world.hold ? new Promise((done) => (world.release = () => done(taskList(world.rows)))) : taskList(world.rows);
      },
    });
    await waitFor(() => expect(card('Open')).toHaveTextContent('3'));
    return { it, world };
  }

  it('on return the set of the last visit shows whole, marked with its age until the new one lands', async () => {
    const { it, world } = await heldBack();
    expect(screen.queryByText(/^as of/)).toBeNull();
    // Only the project of #1 changes: every total stays what it was.
    world.hold = true;
    world.rows = world.rows.map((row) => (row.short_id === 1 ? { ...row, project: 'web', title: 'Moved' } : row));
    await it.user.click(screen.getByRole('link', { name: /^Tasks, / }));
    await it.user.click(screen.getByRole('link', { name: /^Dashboard/ }));

    expect(screen.getByText(/^as of \d\d:\d\d · reading again$/)).toBeInTheDocument();
    expect(card('Open')).toHaveTextContent(/^3Open/);
    expect(document.querySelector('header')).toHaveTextContent('3 open');
    expect(within(panel('Projects')).getByRole('link', { name: /^api: 2/ })).toBeInTheDocument();
    expect(screen.getByRole('grid', { name: 'Working set' })).toHaveTextContent('Renew the certificate');

    await act(async () => world.release());
    expect(screen.queryByText(/^as of/)).toBeNull();
    expect(within(panel('Projects')).getByRole('link', { name: /^web: 2/ })).toBeInTheDocument();
    expect(screen.getByRole('grid', { name: 'Working set' })).toHaveTextContent('Moved');
  });

  it('offline the set stays, and says from when it is', async () => {
    const { it } = await heldBack();
    await act(async () => {
      await it.controller.stop();
    });
    expect(card('Open')).toHaveTextContent(/^3Open/);
    expect(screen.getByText(/^as of \d\d:\d\d$/)).toBeInTheDocument();
  });

  it('the queue and the counts beside the links move with the tiles, not before them', async () => {
    const { it, world } = await heldBack();
    const queue = () => [...screen.getByRole('grid', { name: 'Working set' }).querySelectorAll('[data-short-id]')].map((row) => row.getAttribute('data-short-id'));
    const nav = screen.getByRole('navigation', { name: 'Screens' });
    expect(queue()).toEqual(['1', '3']);
    expect(within(nav).getByRole('link', { name: 'Tasks, 2 to work on' })).toBeInTheDocument();
    world.hold = true;
    world.rows = world.rows.filter((row) => row.short_id !== 1);
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'done', short_id: 1, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(queue()).toEqual(['1', '3']);
    expect(card('Open')).toHaveTextContent(/^3Open/);
    await act(async () => world.release());
    expect(queue()).toEqual(['3']);
    expect(card('Open')).toHaveTextContent(/^2Open/);
    expect(within(nav).getByRole('link', { name: 'Tasks, 1 to work on' })).toBeInTheDocument();
  });

  it('reads the events first and the tasks last, and leaves an archived project out of the queue as the daemon does', async () => {
    const rows = [taskRow({ short_id: 1, project: 'old' }), taskRow({ short_id: 2, project: 'new' })];
    const projects = (params: Record<string, unknown>) => {
      const all = [project('new'), ...(params['include_archived'] === true ? [project('old', { archived: true })] : [])];
      return { count: all.length, store_empty: false, projects: all };
    };
    const it = await live(panelled({ 'project.list': projects }, rows));
    await within(panel('Projects')).findByRole('link', { name: /^old: 1/ });
    const grid = screen.getByRole('grid', { name: 'Working set' });
    expect([...grid.querySelectorAll('[data-short-id]')].map((row) => row.getAttribute('data-short-id'))).toEqual(['2']);
    const asked = it.transport.calls.filter((call) => call.params['limit'] === 10_000).map((call) => call.method);
    expect(asked).toEqual(['event.list', 'task.list']);
  });

  it('says that a trend is approximate in the name and the tooltip of its tile, and nowhere on the page', async () => {
    // #3 runs without a start in the log, and #20 was made without an add.
    await live(panelled({}, [...OPEN_ROWS, ...FINISHED, taskRow({ short_id: 20, created: ago(2) })]));
    await waitFor(() => expect(card('Open')).toHaveAccessibleName('4 Open, trend approximate'));
    expect(card('Open')).toHaveAttribute('title', 'Approximate trend: 2 tasks without a usable log count from their created and completed dates');
    expect(card('Open').querySelector('.spark')).not.toBeNull();
    expect(document.body).not.toHaveTextContent(/log/);
  });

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

describe('ProjectsScreen', () => {
  const PROJECTS = {
    count: 2,
    store_empty: false,
    projects: [
      project('tasqx', { description: 'the task manager', default: true }),
      project('old', { archived: true }),
    ],
  };

  it('lists the projects and walks into Tasks filtered by one', async () => {
    const it = await live(baselineScript(PAGE, { 'project.list': PROJECTS }), '#/projects');

    const rows = screen.getAllByRole('button', { name: /tasqx|old/ });
    expect(rows[0]).toHaveTextContent('the task manager');
    expect(rows[0]).toHaveTextContent('default');
    expect(within(rows[1] as HTMLElement).getByText('archived')).toHaveClass('pill');

    await it.user.click(rows[0] as HTMLElement);
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?filter=project%3Atasqx'));
  });

  it('shows each project’s open and done counts from report.summary grouped by project', async () => {
    const byProject = (params: Record<string, unknown>) =>
      params['group_by'] === 'project'
        ? {
            ...SUMMARY,
            groups: params['filter'] === 'status:done' ? [{ project: 'tasqx', count: 2 }] : [{ project: 'tasqx', count: 7 }],
          }
        : SUMMARY;
    await live(baselineScript(PAGE, { 'project.list': PROJECTS, 'report.summary': byProject }), '#/projects');

    await waitFor(() => expect(screen.getByRole('button', { name: /tasqx/ })).toHaveTextContent('5 open'));
    expect(screen.getByRole('button', { name: /tasqx/ })).toHaveTextContent('2 done');
    expect(screen.getByRole('button', { name: /old/ })).toHaveTextContent('0 open');
  });

  it('says it is not connected rather than that there are no projects', () => {
    mount(harness(baselineScript(PAGE), '#/projects'));
    expect(screen.getByText('Connect to the tasqx daemon to list projects.')).toBeInTheDocument();
  });
});
