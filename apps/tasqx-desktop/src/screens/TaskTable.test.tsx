import { act, screen, waitFor, within } from '@testing-library/react';

import { ApiError } from '../api/envelope';
import { applyTheme } from '../shell/theme';
import { SCRIPTED_CAPABILITIES } from '../test/capabilities';
import { baselineScript, harness, live, mount } from '../test/harness';
import { taskDetail, taskList, taskRow } from '../test/scripted';
import { isOverdue } from '../state/due';

const ROWS = Array.from({ length: 50 }, (_, at) => taskRow({ short_id: at + 1, urgency: 6 }));
const PAGE = taskList(ROWS, { total: 312, next_offset: 50 });

const DAY = 86_400_000;
const iso = (offset: number): string => new Date(Date.now() + offset).toISOString();

/** Rows plus the header. */
function rowCount(): number {
  return screen.getAllByRole('row').length;
}

describe('isOverdue', () => {
  const now = Date.parse('2026-09-19T12:00:00.000Z');

  it('is a past due date on a task that is still open', () => {
    expect(isOverdue({ due: '2026-09-18T12:00:00.000Z', status: 'pending' }, now)).toBe(true);
    expect(isOverdue({ due: '2026-09-20T12:00:00.000Z', status: 'pending' }, now)).toBe(false);
    expect(isOverdue({ due: null, status: 'pending' }, now)).toBe(false);
  });

  it('is never a closed task, however old the date', () => {
    expect(isOverdue({ due: '2020-01-01T00:00:00.000Z', status: 'done' }, now)).toBe(false);
    expect(isOverdue({ due: '2020-01-01T00:00:00.000Z', status: 'cancelled' }, now)).toBe(false);
  });
});

describe('TaskTable', () => {
  it('marks a blocked row on its state rail, and a re-read row that lost its blockers loses the mark', async () => {
    const it = await live(baselineScript(PAGE));
    const railOf = (index: number): HTMLElement =>
      within(screen.getAllByRole('row')[index] as HTMLElement).getAllByRole('gridcell')[0] as HTMLElement;

    act(() => it.store.patchRow(taskDetail({ short_id: 2, depends_on: [7, 9], blocked: true })));
    expect(within(railOf(2)).getByRole('img', { name: 'blocked' })).toBeInTheDocument();

    act(() => it.store.patchRow(taskDetail({ short_id: 2, depends_on: [], blocked: false })));
    expect(within(railOf(2)).queryByRole('img')).not.toBeInTheDocument();
  });

  it('focus on a row that leaves the list goes to the row in its place, then to the screen (D307)', async () => {
    const it = await live(baselineScript(taskList([1, 2, 3].map((id) => taskRow({ short_id: id })))), '#/tasks');
    const row = (id: number) => document.querySelector<HTMLElement>(`[data-short-id="${id}"]`);
    row(2)!.focus();
    act(() => it.store.setTasks(taskList([1, 3].map((id) => taskRow({ short_id: id }))), 0));
    expect(row(3)).toHaveFocus();
    act(() => it.store.setTasks(taskList([taskRow({ short_id: 1 })]), 0));
    expect(row(1)).toHaveFocus();
    act(() => it.store.setTasks(taskList([]), 0));
    expect(document.getElementById('main-content')).toHaveFocus();
  });

  it('a list that changes while focus is elsewhere takes no focus', async () => {
    const it = await live(baselineScript(taskList([1, 2].map((id) => taskRow({ short_id: id })))), '#/tasks');
    document.querySelector<HTMLElement>('[data-short-id="2"]')!.focus();
    screen.getByLabelText('Filter').focus();
    act(() => it.store.setTasks(taskList([taskRow({ short_id: 1 })]), 0));
    expect(screen.getByLabelText('Filter')).toHaveFocus();
  });

  it('renders one page of rows as a grid that counts the whole result', async () => {
    await live(baselineScript(PAGE), '#/tasks');

    const grid = screen.getByRole('grid', { name: 'Tasks' });
    expect(grid).toHaveAttribute('aria-rowcount', '313');
    expect(rowCount()).toBe(51);
    // The TUI queue's columns (D307): the rail's header is for screen readers only.
    expect(screen.getAllByRole('columnheader').map((cell) => cell.textContent)).toEqual([
      'State',
      'ID',
      'Task',
      'Project',
      'Tags',
      // The default order is urgency, highest first, and its header says so.
      'Urgency ↓',
      'Due',
    ]);
    // One page is one task.list; a task.get per row is what D160 forbids.
    expect(screen.getAllByRole('row')[1]).toHaveAttribute('aria-rowindex', '2');
  });

  it('sorts by a column header and says which way round', async () => {
    const it = await live(baselineScript(PAGE));

    await it.user.click(screen.getByRole('button', { name: 'Task' }));
    await waitFor(() => expect(it.store.getRoute().sort).toEqual(['title']));
    expect(window.location.hash).toContain('sort=title');
    await waitFor(() =>
      expect(screen.getAllByRole('columnheader')[2]).toHaveAttribute('aria-sort', 'ascending'),
    );

    await it.user.click(screen.getByRole('button', { name: /^Task/ }));
    await waitFor(() =>
      expect(screen.getAllByRole('columnheader')[2]).toHaveAttribute('aria-sort', 'descending'),
    );
    expect(it.transport.calls.filter((call) => call.method === 'task.list').at(-1)?.params).toMatchObject({
      sort: ['-title'],
    });
  });

  it('moves with j and k and selects with Enter', async () => {
    const it = await live(baselineScript(PAGE, { 'task.get': taskDetail({ short_id: 3, title: 'Third' }) }));

    const rows = screen.getAllByRole('row');
    expect(rows[1]).toHaveAttribute('tabindex', '0');
    act(() => rows[1]?.focus());

    await it.user.keyboard('jj');
    expect(screen.getAllByRole('row')[3]).toHaveFocus();
    await it.user.keyboard('k');
    expect(screen.getAllByRole('row')[2]).toHaveFocus();
    await it.user.keyboard('j{Enter}');

    await waitFor(() => expect(screen.getAllByRole('row')[3]).toHaveAttribute('aria-selected', 'true'));
    expect(window.location.hash).toContain('sel=3');
    expect(it.store.getState().selected.data?.title).toBe('Third');
  });

  it('a modifier chord on a row is the shell’s: Ctrl+K opens search and the row keeps focus (D307)', async () => {
    const it = await live(baselineScript(PAGE), '#/tasks?sel=3');
    await it.user.keyboard('j');
    const third = screen.getAllByRole('row')[3] as HTMLElement;
    expect(third).toHaveFocus();

    await it.user.keyboard('{Control>}k{/Control}');
    expect(screen.getByRole('dialog', { name: 'Command palette' })).toBeInTheDocument();
    await it.user.keyboard('{Escape}');
    expect(third).toHaveFocus();
    expect(third).toHaveAttribute('aria-selected', 'true');
  });

  it('j from outside the list lands on the selected row, and typing a j does not', async () => {
    const it = await live(baselineScript(PAGE), '#/tasks?sel=3');

    await it.user.keyboard('j');
    expect(screen.getAllByRole('row')[3]).toHaveFocus();

    act(() => (document.activeElement as HTMLElement).blur());
    await it.user.click(screen.getByLabelText('Filter'));
    await it.user.keyboard('j');
    expect(screen.getByLabelText('Filter')).toHaveFocus();
    expect(screen.getByLabelText('Filter')).toHaveValue('@workingj');
  });

  it('selects on click and reads that one task, once', async () => {
    const it = await live(baselineScript(PAGE, { 'task.get': taskDetail({ short_id: 2, title: 'Second' }) }));
    it.transport.clearCalls();

    await it.user.click(screen.getAllByRole('row')[2] as HTMLElement);

    await waitFor(() => expect(it.transport.countOf('task.get')).toBe(1));
    expect(it.transport.calls[0]?.params).toMatchObject({ ref: 2 });
    expect(screen.getAllByRole('row')[2]).toHaveAttribute('aria-selected', 'true');
    expect(screen.getAllByRole('row')[1]).toHaveAttribute('aria-selected', 'false');
  });

  it('shows urgency as a four-cell gauge full at the scale of the daemon, read as letter and figure', async () => {
    await live(
      baselineScript(
        taskList([taskRow({ short_id: 1, urgency: 12, priority: 'H' }), taskRow({ short_id: 2, urgency: 3, priority: null })]),
      ),
    );

    const fills = (meter: Element | undefined) =>
      Array.from(meter?.querySelectorAll<HTMLElement>('.gauge i') ?? []).map((cell) => cell.style.getPropertyValue('--fill'));
    const meters = screen.getAllByRole('meter', { name: 'Urgency' });
    expect(meters[0]).toHaveAttribute('aria-valuenow', '12');
    expect(meters[0]).toHaveAttribute('aria-valuemax', '12');
    expect(meters[0]).toHaveAttribute('aria-valuetext', 'H 12.0');
    expect(meters[0]).toHaveClass('urg-high');
    expect(fills(meters[0])).toEqual(['1', '1', '1', '1']);
    expect(meters[1]).toHaveAttribute('aria-valuetext', '3.0');
    expect(meters[1]).toHaveClass('urg-low');
    expect(fills(meters[1])).toEqual(['1', '0', '0', '0']);
  });

  it('shows the letter and the figure alone for a daemon that does not say when the gauge is full (D369)', async () => {
    const page = taskList([taskRow({ short_id: 1, urgency: 12, priority: 'H' })]);
    await live(baselineScript(page, { 'core.capabilities': { ...SCRIPTED_CAPABILITIES, urgency_full: undefined } }));
    const cell = screen.getByRole('img', { name: 'Urgency H 12.0' });
    expect(cell).toHaveTextContent('H12.0');
    expect(cell).toHaveClass('urg', { exact: true });
    expect(cell.querySelector('.gauge')).toBeNull();
    expect(screen.queryByRole('meter', { name: 'Urgency' })).toBeNull();
  });

  it('reads an overdue date in danger and keeps the instant in the tooltip', async () => {
    await live(
      baselineScript(
        taskList([
          taskRow({ short_id: 1, due: iso(-3 * DAY) }),
          taskRow({ short_id: 2, due: iso(3 * DAY) }),
        ]),
      ),
    );

    const rows = screen.getAllByRole('row');
    const overdue = within(rows[1] as HTMLElement).getAllByRole('gridcell')[6];
    expect(overdue).toHaveClass('due-late');
    expect(overdue).toHaveTextContent('! 3d ago');
    expect(overdue).toHaveAttribute('title', expect.stringMatching(/^\d{4}-/));
    expect(within(rows[2] as HTMLElement).getAllByRole('gridcell')[6]).not.toHaveClass('due-late');
  });

  it('names a deadline at the end of its day by its date, in the cell and in the tooltip (#151)', async () => {
    await live(baselineScript(taskList([taskRow({ short_id: 1, due: '2099-12-21T23:59:59Z' })])));
    const due = within(screen.getAllByRole('row')[1] as HTMLElement).getAllByRole('gridcell')[6];
    expect(due).toHaveTextContent(/^21 Dec 99$/);
    expect(due).toHaveAttribute('title', '2099-12-21');
  });

  it('fills the grid with skeleton rows while the first page is in flight', () => {
    const it = harness(baselineScript(PAGE));
    it.store.startLoading('tasks');
    mount(it);

    const grid = screen.getByRole('grid', { name: 'Working set' });
    expect(grid).toHaveAttribute('aria-busy', 'true');
    expect(grid.querySelectorAll('.skeleton').length).toBeGreaterThan(0);
    // A skeleton is decoration, so it never reaches the accessibility tree.
    expect(rowCount()).toBe(1);
  });

  it('says nothing matched when the store has tasks but this filter finds none', async () => {
    await live(baselineScript(taskList([])));
    expect(screen.getByText('Nothing in this list')).toBeInTheDocument();
  });

  it('keeps the daemon’s words on an error and offers one retry', async () => {
    const it = harness(baselineScript(PAGE));
    it.store.fail('tasks', new ApiError('internal', 'sqlite: database is locked'));
    mount(it);

    expect(screen.getByText('Could not load tasks')).toBeInTheDocument();
    expect(screen.getByText('internal')).toHaveClass('mono');
    expect(screen.getByText(/sqlite: database is locked/)).toBeInTheDocument();

    await it.user.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(it.controller.getState().status).not.toBe('disconnected'));
  });

  it('before the first connect it is loading, never an empty store', () => {
    mount(harness(baselineScript(PAGE)));
    const grid = screen.getByRole('grid', { name: 'Working set' });
    expect(grid.querySelectorAll('.skeleton').length).toBeGreaterThan(0);
    expect(screen.queryByText('No tasks yet')).not.toBeInTheDocument();
  });

  it('keeps stale rows on screen, marked busy, while the connection says it is not live', () => {
    const it = harness(baselineScript(PAGE), '#/tasks');
    it.store.setTasks(PAGE, 0);
    mount(it);

    expect(rowCount()).toBe(51);
    expect(screen.getByRole('grid', { name: 'Tasks' })).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByTestId('connection-status')).not.toHaveTextContent('live');
  });

  it('renders in both themes', async () => {
    await live(baselineScript(PAGE), '#/tasks');

    for (const theme of ['dark', 'light'] as const) {
      act(() => applyTheme(theme));
      expect(document.documentElement.dataset.theme).toBe(theme);
      expect(screen.getByRole('grid', { name: 'Tasks' })).toBeInTheDocument();
      expect(rowCount()).toBe(51);
    }
  });
});
