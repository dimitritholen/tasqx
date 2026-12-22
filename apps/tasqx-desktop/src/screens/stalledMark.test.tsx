import { act, screen, waitFor, within } from '@testing-library/react';

import { ago, atNoon, card, OPEN_ROWS, panelled } from '../test/dashboard';
import { baselineScript, live } from '../test/harness';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';

const STALLED = { short_id: 3, title: 'Ship the page', status: 'active', active_since: ago(5), stalled_since: ago(3) };
const HELD = { ...STALLED, claimed_by: 'builder-2' };
const rowOf = (id: number) => document.querySelector<HTMLElement>(`[data-short-id="${id}"]`)!;
const dashReads = (it: Awaited<ReturnType<typeof live>>) =>
  it.transport.calls.filter((call) => call.method === 'task.list' && call.params['limit'] === 10_000);

describe('the mark of a task without progress (D359, task #291)', () => {
  atNoon();

  it('stands on the rail and in the Due cell, in words, with who holds it', async () => {
    await live(baselineScript(taskList([taskRow(HELD), taskRow({ short_id: 4, status: 'active', active_since: ago(1) })])), '#/tasks');
    const mark = within(rowOf(3)).getByRole('img', { name: 'stalled 3d, claimed by builder-2' });
    expect(mark).toHaveTextContent('▷');
    expect(rowOf(3)).toHaveTextContent('▷ stalled 3d');
    expect(within(rowOf(4)).getByRole('img', { name: 'running' })).toBeInTheDocument();
    expect(screen.getByText(/stalled \(no progress\)/)).toBeInTheDocument();
  });

  it('stays when the task is opened, and the pane and the line under the row say it too', async () => {
    const it = await live(baselineScript(taskList([taskRow(HELD)]), { 'task.get': taskDetail({ ...HELD, stalled_since: undefined }) }), '#/tasks');
    await it.user.click(rowOf(3));
    await waitFor(() => expect(it.store.getState().selected.data?.short_id).toBe(3));
    expect(within(rowOf(3)).getByRole('img', { name: /stalled 3d/ })).toBeInTheDocument();
    expect(rowOf(3)).toHaveTextContent('No progress for 3 daysclaimed by builder-2');
    await it.user.keyboard('i');
    expect(await screen.findByText('No progress for 3 days · claimed by builder-2')).toBeInTheDocument();
  });

  it('goes with the first change of the task, and does not wait for the list', async () => {
    const it = await live(baselineScript(taskList([taskRow({ ...STALLED, _rev: 2 })])), '#/tasks');
    act(() => it.store.patchRow(taskDetail({ ...STALLED, stalled_since: undefined, _rev: 3 })));
    expect(within(rowOf(3)).getByRole('img', { name: 'running' })).toBeInTheDocument();
  });

  it('is on the dashboard, in the queue and on the Active tile, before a task that runs longer', async () => {
    const rows = [...OPEN_ROWS.filter((row) => row.short_id !== 3), taskRow(HELD), taskRow({ short_id: 5, status: 'active', active_since: ago(9) })];
    const it = await live(panelled({}, rows));
    await waitFor(() => expect(card('Running')).toHaveTextContent('#3 · stalled 3d'));
    expect(within(rowOf(3)).getByRole('img', { name: 'stalled 3d, claimed by builder-2' })).toBeInTheDocument();
    expect(dashReads(it)).toHaveLength(1);
  });

  it('an older daemon that refuses the field is asked once without it, and not again', async () => {
    const base = panelled();
    const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await live({
      ...base,
      'task.list': (params: Record<string, unknown>) =>
        (params['fields'] as string[] | undefined)?.includes('stalled_since') ? fails('bad_request', 'unknown field "stalled_since"') : list(params),
    });
    await waitFor(() => expect(card('Running')).toHaveTextContent('#3 · 1d'));
    expect(dashReads(it)).toHaveLength(2);
    await it.user.keyboard('r');
    await waitFor(() => expect(dashReads(it).length).toBeGreaterThan(2));
    expect(dashReads(it).slice(1).every((call) => !(call.params['fields'] as string[]).includes('stalled_since'))).toBe(true);
  });
});
