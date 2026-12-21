import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { doneFilter } from '../state/days';
import { PAGE_SIZE } from '../api/baseline';
import { ApiError } from '../api/envelope';
import { baselineScript, live } from '../test/harness';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';
import { NO_PREFILL, prefillOf, routeStateOf, screenRouteState, toggleSort } from './route';
import { pageLabel } from './TasksScreen';

const ROWS = Array.from({ length: PAGE_SIZE }, (_, at) => taskRow({ short_id: at + 1 }));
const PAGE = taskList(ROWS, { total: 312, next_offset: PAGE_SIZE });

/** Every `task.list` for the page on screen, in the order they were made. */
function pageCalls(transport: { calls: { method: string; params: Record<string, unknown> }[] }) {
  return transport.calls.filter(
    (call) => call.method === 'task.list' && call.params['limit'] === PAGE_SIZE,
  );
}

describe('routeStateOf', () => {
  it('reads filter, sort, page and selection out of the query', () => {
    expect(routeStateOf({ filter: 'project:tasqx', sort: '-due', page: '2', sel: '7' })).toEqual({
      filter: 'project:tasqx',
      sort: ['-due'],
      page: 2,
      sel: 7,
    });
  });

  it('falls back to the working set and ignores a sort key the engine has not got', () => {
    expect(routeStateOf({})).toEqual({ filter: '@working', sort: ['-urgency'], page: 0, sel: null });
    expect(routeStateOf({ sort: 'colour' }).sort).toEqual(['-urgency']);
    expect(routeStateOf({ page: 'x', sel: '-1' })).toMatchObject({ page: 0, sel: null });
  });

  it('lets a screen fix what the query may not decide', () => {
    const route = routeStateOf({ filter: 'status:done', page: '4', sel: '3' }, { filter: '@working', page: 0 });
    expect(route).toEqual({ filter: '@working', sort: ['-urgency'], page: 0, sel: 3 });
  });
});

describe('toggleSort', () => {
  it('flips the direction of the key already sorted on', () => {
    expect(toggleSort(['title'], 'title')).toBe('-title');
    expect(toggleSort(['-title'], 'title')).toBe('title');
  });

  it('starts a new key the way it is most often read', () => {
    expect(toggleSort(['-urgency'], 'title')).toBe('title');
    expect(toggleSort(['title'], 'urgency')).toBe('-urgency');
    expect(toggleSort(['title'], 'modified')).toBe('-modified');
  });
});

describe('pageLabel', () => {
  it('counts from one, in the server’s numbers', () => {
    expect(pageLabel(0, 50, 312)).toBe('1–50 of 312');
    expect(pageLabel(300, 12, 312)).toBe('301–312 of 312');
    expect(pageLabel(0, 0, 0)).toBe('No tasks');
  });
});

describe('TasksScreen', () => {
  it('opens on the filter, sort, page and selection the hash names', async () => {
    const it = await live(
      baselineScript(PAGE, { 'task.get': taskDetail({ short_id: 7, title: 'Deep link' }) }),
      '#/tasks?filter=project%3Atasqx&page=2&sel=7&sort=due',
      // A deep link to a selection, in a window whose pane was left open.
      { pane: 'open' },
    );

    expect(pageCalls(it.transport)[0]?.params).toEqual({
      filter: 'project:tasqx',
      sort: ['due'],
      limit: PAGE_SIZE,
      offset: 100,
    });
    expect(it.transport.calls.at(-1)).toMatchObject({ method: 'task.get', params: { ref: 7 } });
    expect(screen.getByLabelText('Filter')).toHaveValue('project:tasqx');
    expect(screen.getByLabelText('Sort')).toHaveValue('due');
    expect(screen.getByRole('complementary', { name: 'Inspector' })).toHaveTextContent('Deep link');
  });

  it('ignores a superseded empty reply: the newer query keeps its rows, the pane and the selection (D307)', async () => {
    // Codex review round 2, finding 3: an empty reply to an older filter,
    // released while a newer one was pending, cleared sel and closed the pane.
    const base = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
    let releaseEmpty: (value: unknown) => void = () => undefined;
    let releaseRows: (value: unknown) => void = () => undefined;
    const it = await live(
      baselineScript(PAGE, {
        'task.get': taskDetail({ short_id: 3, title: 'Kept in the pane' }),
        'task.list': (params: Record<string, unknown>) => {
          if (params['filter'] === '+nothing') return new Promise((resolve) => (releaseEmpty = resolve));
          if (params['filter'] === '+some') return new Promise((resolve) => (releaseRows = resolve));
          return base(params);
        },
      }),
      '#/tasks?sel=3',
      { pane: 'open' },
    );
    const pane = () => screen.queryByRole('complementary', { name: 'Inspector' });
    expect(pane()).toHaveTextContent('Kept in the pane');

    const field = () => screen.getByLabelText('Filter');
    await it.user.clear(field());
    await it.user.type(field(), '+nothing{Enter}');
    await waitFor(() => expect(pageCalls(it.transport).at(-1)?.params).toMatchObject({ filter: '+nothing' }));
    await it.user.clear(field());
    await it.user.type(field(), '+some{Enter}');
    await waitFor(() => expect(pageCalls(it.transport).at(-1)?.params).toMatchObject({ filter: '+some' }));

    // The older, empty answer lands while the newer read is still out.
    await act(async () => releaseEmpty(taskList([], { total: 0 })));
    expect(pane()).toHaveTextContent('Kept in the pane');
    expect(it.store.getRoute().sel).toBe(3);
    expect(screen.queryByText('No task matches this filter')).toBeNull();

    await act(async () => releaseRows(taskList([taskRow({ short_id: 3, title: 'Kept in the pane' })], { total: 1 })));
    await waitFor(() => expect(screen.getByRole('grid', { name: 'Tasks' })).toHaveTextContent('Kept in the pane'));
    expect(pane()).toHaveTextContent('Kept in the pane');
    expect(it.store.getRoute().sel).toBe(3);
  });

  it('closes the pane on an empty reply to the latest query, but not on a failed one (D307)', async () => {
    let releaseEmpty: (value: unknown) => void = () => undefined;
    const base = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await live(
      baselineScript(PAGE, {
        'task.get': taskDetail({ short_id: 3, title: 'Kept in the pane' }),
        'task.list': (params: Record<string, unknown>) => {
          if (params['filter'] === 'statuz:open') return fails('bad_request', 'unknown filter token');
          if (params['filter'] === '+nothing') return new Promise((resolve) => (releaseEmpty = resolve));
          return base(params);
        },
      }),
      '#/tasks?sel=3',
      { pane: 'open' },
    );
    const pane = () => screen.queryByRole('complementary', { name: 'Inspector' });
    const field = () => screen.getByLabelText('Filter');
    await it.user.clear(field());
    await it.user.type(field(), 'statuz:open{Enter}');
    await waitFor(() => expect(it.store.getState().tasks.error).not.toBeNull());
    expect(pane()).toHaveTextContent('Kept in the pane');

    await it.user.clear(field());
    await it.user.type(field(), '+nothing{Enter}');
    await waitFor(() => expect(pageCalls(it.transport).at(-1)?.params).toMatchObject({ filter: '+nothing' }));
    await act(async () => releaseEmpty(taskList([], { total: 0 })));
    await waitFor(() => expect(pane()).toBeNull());
    expect(it.store.getRoute().sel).toBeNull();
  });

  it.each([
    ['answers', () => taskList([taskRow({ short_id: 8, title: 'Beta row' })], { total: 1 })],
    ['fails', () => fails('bad_request', 'unknown filter token')],
  ])('a filter changed during a sync is read once on return to live, when that read %s (D307)', async (how, beta) => {
    // Codex review round 3, finding 4: the filter reached the store while the
    // baseline read @working, so on live nothing had moved and nothing read it.
    const base = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
    let hold = false;
    let release: (value: unknown) => void = () => undefined;
    const it = await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) => {
          if (params['filter'] === 'project:beta') return beta();
          if (hold && params['filter'] === '@working' && params['limit'] !== 1) return new Promise((resolve) => (release = resolve));
          return base(params);
        },
      }),
      '#/tasks',
    );
    const betaReads = () => pageCalls(it.transport).filter((call) => call.params['filter'] === 'project:beta').length;
    hold = true;
    it.transport.clearCalls();
    await act(async () => it.controller.resync('refresh'));
    await waitFor(() => expect(pageCalls(it.transport)).toHaveLength(1));
    await act(async () => {
      window.location.hash = '#/tasks?filter=project%3Abeta';
    });
    await waitFor(() => expect(it.store.getRoute().filter).toBe('project:beta'));
    expect(betaReads()).toBe(0);
    await act(async () => release(PAGE));
    await waitFor(() => expect(it.controller.getState().status).toBe('live'));

    await waitFor(() => expect(it.store.getState().tasks.loading).toBe(false));
    if (how === 'answers') await screen.findByText('Beta row');
    else await waitFor(() => expect(it.store.getState().tasks.error?.code).toBe('bad_request'));
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(betaReads()).toBe(1);
    expect(it.controller.getState().status).toBe('live');
  });

  it('a task selected during a sync is loaded on return to live (D307)', async () => {
    let hold = false;
    let release: (value: unknown) => void = () => undefined;
    const it = await live(
      baselineScript(PAGE, {
        'task.get': (params: Record<string, unknown>) => {
          const ref = Number(params['ref']);
          if (hold && ref === 1) return new Promise((resolve) => (release = resolve));
          return taskDetail({ short_id: ref, title: `Detail ${ref}` });
        },
      }),
      '#/tasks?sel=1',
      { pane: 'open' },
    );
    hold = true;
    it.transport.clearCalls();
    await act(async () => it.controller.resync('refresh'));
    await waitFor(() => expect(it.transport.countOf('task.get')).toBe(1));
    await act(async () => {
      window.location.hash = '#/tasks?sel=2';
    });
    await waitFor(() => expect(it.store.getRoute().sel).toBe(2));
    await act(async () => release(taskDetail({ short_id: 1, title: 'Detail 1' })));

    await waitFor(() => expect(screen.getByRole('complementary', { name: 'Inspector' })).toHaveTextContent('Detail 2'));
    expect(it.transport.countOf('task.get')).toBe(2);
  });

  it('applies the filter on Enter and starts again at the first page', async () => {
    const it = await live(baselineScript(PAGE), '#/tasks?page=2');
    it.transport.clearCalls();

    const field = screen.getByLabelText('Filter');
    expect(field).toHaveAccessibleDescription(/@working, project:tasqx, due.before:today/);
    await it.user.clear(field);
    await it.user.type(field, '+dashboard{Enter}');

    await waitFor(() => expect(it.store.getRoute()).toMatchObject({ filter: '+dashboard', page: 0 }));
    expect(window.location.hash).toBe('#/tasks?filter=%2Bdashboard');
    expect(pageCalls(it.transport).at(-1)?.params).toMatchObject({ filter: '+dashboard', offset: 0 });
  });

  it('shows the daemon’s complaint about a filter under the field, verbatim', async () => {
    const message = 'unknown filter token: "statuz:open"';
    const it = await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) =>
          params['filter'] === 'statuz:open' ? fails('bad_request', message) : PAGE,
      }),
      '#/tasks',
    );

    const field = screen.getByLabelText('Filter');
    await it.user.clear(field);
    await it.user.type(field, 'statuz:open{Enter}');

    // Under the field, in the daemon's spelling, with the method that refused it.
    const bar = document.querySelector('.filter-group') as HTMLElement;
    await waitFor(() => expect(within(bar).getByRole('alert')).toHaveTextContent(`task.list → bad_request: ${message}`));
    // The field is remounted on the route's new filter, so re-read it.
    const applied = screen.getByLabelText('Filter');
    expect(applied).toHaveAccessibleDescription(new RegExp(message.replace(/["]/g, '"')));
    expect(applied).toBeInvalid();
    // The rows that last loaded stay, and say that is what they are (D307).
    expect(screen.getByText('Showing the last result that loaded, kept until the filter is fixed.')).toBeInTheDocument();
    expect(screen.getAllByRole('row').length).toBeGreaterThan(1);
  });

  it('a filter naming an unknown project says so under the field, over labelled rows, after a refresh too (#145, D307)', async () => {
    // Codex review round 4, finding 2: not_found kept the old rows on screen
    // under the new filter with nothing to say they did not match it.
    const message = 'project not found: missing';
    const it = await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) =>
          params['filter'] === 'project:missing' ? fails('not_found', message) : PAGE,
      }),
      '#/tasks',
    );
    const shown = async () => {
      const bar = document.querySelector('.filter-group') as HTMLElement;
      await waitFor(() => expect(within(bar).getByRole('alert')).toHaveTextContent(`task.list → not_found: ${message}`));
      expect(screen.getByLabelText('Filter')).toBeInvalid();
      expect(screen.getByText('Showing the last result that loaded, kept until the filter is fixed.')).toBeInTheDocument();
      expect(screen.getAllByRole('row').length).toBeGreaterThan(1);
    };
    await act(async () => {
      window.location.hash = '#/tasks?filter=project%3Amissing';
    });
    await shown();

    it.transport.clearCalls();
    await act(async () => it.controller.resync('refresh'));
    await waitFor(() => expect(it.controller.getState().status).toBe('live'));
    await shown();
    expect(pageCalls(it.transport)).toHaveLength(1);
  });

  it.each([
    ['bad_request', 'unknown filter token "statuz:open"'],
    ['not_found', 'project not found: missing'],
  ] as const)('a %s refusal with no rows to keep is said once, with no Retry that cannot help (#144, D307)', async (code, message) => {
    await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) => (params['filter'] === 'refused' ? fails(code, message) : PAGE),
      }),
      '#/tasks?filter=refused',
    );
    await waitFor(() => expect(screen.getAllByText(new RegExp(message))).toHaveLength(1));
    expect(screen.queryByText('Could not load tasks')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
    expect(screen.queryByText('No task matches this filter')).toBeNull();
  });

  it('a failure that is not about the filter still offers Retry (#144)', async () => {
    const it = await live(baselineScript(taskList([])), '#/tasks');
    act(() => it.store.fail('tasks', new ApiError('internal', 'sqlite: database is locked')));
    expect(screen.getByText('Could not load tasks')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(screen.getByLabelText('Filter')).toBeValid();
  });

  it('a last page emptied by a change elsewhere gives way to the page before it (D307)', async () => {
    let total = 51;
    const it = await live(
      baselineScript(PAGE, {
        'task.get': taskDetail({ short_id: 51, title: 'Just completed', status: 'done' }),
        'task.list': (params: Record<string, unknown>) =>
          params['offset'] === PAGE_SIZE
            ? taskList(total > PAGE_SIZE ? [taskRow({ short_id: 51 })] : [], { total })
            : taskList(ROWS, { total }),
      }),
      '#/tasks?page=1&sel=51',
      { pane: 'open' },
    );
    expect(screen.getByText('51–51 of 51')).toBeInTheDocument();
    total = 50;
    it.transport.pushEvent({ entity: 'task', op: 'done', entity_id: 'uuid-51', short_id: 51, _rev: 6 });
    expect(await screen.findByText('1–50 of 50')).toBeInTheDocument();
    expect(it.store.getRoute()).toMatchObject({ page: 0, sel: 51 });
    expect(screen.getByRole('complementary', { name: 'Inspector' })).toHaveTextContent('Just completed');
  });

  it('offers the eight sort keys both ways round and re-reads the page', async () => {
    const it = await live(baselineScript(PAGE), '#/tasks');
    const select = screen.getByLabelText('Sort');
    expect(select.querySelectorAll('option')).toHaveLength(16);

    await it.user.selectOptions(select, '-due');

    await waitFor(() => expect(it.store.getRoute().sort).toEqual(['-due']));
    expect(pageCalls(it.transport).at(-1)?.params).toMatchObject({ sort: ['-due'] });
  });

  it('pages with the footer buttons and stops at both ends', async () => {
    const it = await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) =>
          params['offset'] === 300 ? taskList(ROWS.slice(0, 12), { total: 312 }) : PAGE,
      }),
      '#/tasks',
    );

    expect(screen.getByText('1–50 of 312')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Next' })).toBeEnabled();

    await it.user.click(screen.getByRole('button', { name: 'Next' }));

    await waitFor(() => expect(screen.getByText('51–100 of 312')).toBeInTheDocument());
    expect(window.location.hash).toContain('page=1');
    expect(screen.getByRole('button', { name: 'Previous' })).toBeEnabled();
  });

  it('pages with [ and ] too, and the last page disables Next', async () => {
    const it = await live(
      baselineScript(PAGE, {
        'task.list': (params: Record<string, unknown>) =>
          params['offset'] === 100 ? taskList(ROWS.slice(0, 12), { total: 112 }) : PAGE,
      }),
      '#/tasks?page=1',
    );

    await it.user.keyboard(']');
    await waitFor(() => expect(screen.getByText('101–112 of 112')).toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled();

    await it.user.keyboard('[[');
    await waitFor(() => expect(it.store.getRoute().page).toBe(1));
  });
});

describe('screenRouteState', () => {
  it('is the Tasks query, the dashboard’s fixed working page, and nothing for a screen that reads no rows', () => {
    expect(screenRouteState({ screen: 'tasks', query: { filter: 'project:beta', page: '1' } })).toMatchObject({
      filter: 'project:beta',
      page: 1,
    });
    expect(screenRouteState({ screen: 'dashboard', query: { filter: 'x', page: '3', sort: '-due' } })).toEqual({
      filter: '@working',
      sort: ['-due'],
      page: 0,
      sel: null,
    });
    expect(screenRouteState({ screen: 'notes', query: {} })).toBeNull();
  });
});

describe('prefillOf', () => {
  it('takes one explicit project and the plus-tags, and nothing else (D307)', () => {
    expect(prefillOf('@working project:mobile +a11y due.before:today')).toEqual({ project: 'mobile', tags: ['a11y'] });
    expect(prefillOf('+a +b -c')).toEqual({ project: undefined, tags: ['a', 'b'] });
    // Two projects, or a project test that is not equality, name no project.
    expect(prefillOf('project:a project:b')).toEqual({ project: undefined, tags: [] });
    expect(prefillOf('project.not:a project.has:b')).toEqual({ project: undefined, tags: [] });
    expect(prefillOf('status:done priority:H')).toEqual({ project: undefined, tags: [] });
  });

  it('prefills only a plain conjunction: and joins terms, and quotes, groups or or skip it (D307)', () => {
    // Codex review round 2, finding 4: project:"Home Renovation" +a11y opened
    // the form on project "Home; a split on spaces also took words inside
    // quoted title text for tags, and merged independent or branches.
    expect(prefillOf('project:mobile and +a11y AND +ux')).toEqual({ project: 'mobile', tags: ['a11y', 'ux'] });
    expect(prefillOf('project:"Home Renovation" +a11y')).toEqual(NO_PREFILL);
    expect(prefillOf('"ship +urgent fix" project:web')).toEqual(NO_PREFILL);
    expect(prefillOf('project:web or +urgent')).toEqual(NO_PREFILL);
    expect(prefillOf('project:web OR project:mobile')).toEqual(NO_PREFILL);
    expect(prefillOf('(project:web +a) or +b')).toEqual(NO_PREFILL);
    expect(prefillOf('-urgent project:web')).toEqual({ project: 'web', tags: [] });
  });
});

describe('the Done view moves with the days (D328)', () => {
  const NIGHT = new Date(2026, 11, 21, 23, 59, 30);
  const picker = () => screen.getByRole('combobox', { name: 'Saved view' });
  beforeEach(() => vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'], now: NIGHT }));
  afterEach(() => vi.useRealTimers());
  const pastMidnight = async () => {
    await act(async () => void vi.advanceTimersByTime(61_000));
    await act(async () => undefined);
  };

  /** Opens the view from its tile, as a user would. */
  async function opened() {
    const it = await live(baselineScript(taskList([taskRow({ short_id: 1 })])), '#/dashboard');
    fireEvent.click(screen.getByRole('button', { name: /Done, last 7 days$/ }));
    await waitFor(() => expect(picker()).toHaveDisplayValue('Done, last 7 days'));
    return it;
  }

  it('while it is open', async () => {
    const it = await opened();
    const before = it.store.getRoute().filter;
    await pastMidnight();
    expect(it.store.getRoute().filter).toBe(doneFilter());
    expect(it.store.getRoute().filter).not.toBe(before);
    expect(picker()).toHaveDisplayValue('Done, last 7 days');
  });

  it('and when its address is opened again the next day', async () => {
    const it = await opened();
    const address = window.location.hash;
    window.location.hash = '#/notes';
    await screen.findByRole('heading', { name: 'Notes', level: 1 });
    await pastMidnight();
    window.location.hash = address;
    await waitFor(() => expect(picker()).toHaveDisplayValue('Done, last 7 days'));
    expect(it.store.getRoute().filter).toBe(doneFilter());
  });

  it('until another filter is typed', async () => {
    await opened();
    const field = screen.getByRole('textbox', { name: 'Filter' });
    fireEvent.change(field, { target: { value: 'status:done' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await waitFor(() => expect(picker()).toHaveDisplayValue('Custom'));
    expect(window.location.hash).toBe('#/tasks?filter=status%3Adone');
  });
});
