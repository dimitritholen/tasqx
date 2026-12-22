import { act, cleanup, screen, waitFor, within } from '@testing-library/react';

import { doneFilter } from '../state/days';
import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { ago, atNoon, card, DONE, FINISHED, HISTORY, isTail, NOON, OPEN_ROWS, PAGE, panel, panelled, tail } from '../test/dashboard';
import { baselineScript, COMPLETED_TOTAL, harness, live, mount } from '../test/harness';
import { fails, project, taskList, taskRow } from '../test/scripted';

describe('DashboardScreen', () => {
  atNoon();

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
});
