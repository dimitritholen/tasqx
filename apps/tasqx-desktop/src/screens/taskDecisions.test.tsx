import { act, screen, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { button, calls, check, daemon, DETAIL, EPOCH, held, note, open, pane } from '../test/pane';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';

/** What another client does to a task while a decision on it is on its way, and which of that refuses it (D368, task #276). */

const MOVED = 'expected_rev 7 but task is at rev 8';
const CHECKED: TaskDetail = { ...DETAIL, claimed_by: null, checks: [check('c1', 'it loads')] };
const RUNNING: TaskDetail = { ...CHECKED, status: 'active', active_since: EPOCH };
const CLOSED: TaskDetail = { ...CHECKED, status: 'done' };

const cancel = async ({ user }: Harness): Promise<void> => {
  await user.click(button('More actions for #2'));
  await user.click(within(pane()).getByRole('menuitem', { name: 'Cancel task…' }));
  await user.click(button('Cancel task'));
};
const press = (name: string) => ({ user }: Harness) => user.click(button(name));

/** Decide on `before`, and let `change` land before the daemon answers. What was sent is in `calls`. */
async function race(method: string, decide: (it: Harness) => Promise<void>, before: TaskDetail, change: Partial<TaskDetail>): Promise<Harness> {
  const wire = held();
  let sent = 0;
  const { script, server } = daemon({ [method]: () => (sent++ === 0 ? wire.answer() : { short_id: 2 }) });
  server.task = before;
  const it = await open(script);
  await decide(it);
  await waitFor(() => expect(wire.waiting()).toBe(1));
  server.task = { ...before, ...change, _rev: 8 };
  await wire.release(fails('conflict', MOVED));
  return it;
}

const revs = (it: Harness, method: string) => calls(it, method).map((params) => (params as { expected_rev?: number }).expected_rev);

/** What says nothing of whether the task is open, runs or is somebody's. */
const BESIDE: [string, Partial<TaskDetail>][] = [
  ['a note', { annotations: [note('n1', 'looked at it')], annotations_total: 1 }],
  ['a due date', { due: '2026-10-01T00:00:00Z' }],
];
const TITLE: [string, Partial<TaskDetail>] = ['the title', { title: 'Ship the pricing page and the API' }];

describe('Cancel', () => {
  it.each<[string, TaskDetail, Partial<TaskDetail>, string]>([
    ['started', CHECKED, { active_since: EPOCH }, 'the clock stops'],
    ['stopped', RUNNING, { active_since: null }, 'It leaves the working list'],
    ['started again', RUNNING, { active_since: '2026-09-02T09:00:00.000Z' }, 'the clock stops'],
  ])('is refused when the task was %s meanwhile, and asks again', async (_what, before, change, now) => {
    const it = await race('task.cancel', cancel, before, change);
    const ask = within(pane()).getByRole('group', { name: 'Cancel #2' });
    await waitFor(() => expect(ask).toHaveTextContent('It changed while you were reading.'));
    expect(ask).toHaveTextContent(now);
    expect(revs(it, 'task.cancel')).toEqual([7]);
  });

  it.each(BESIDE)('goes ahead over %s', async (_what, change) => {
    const it = await race('task.cancel', cancel, CHECKED, change);
    await waitFor(() => expect(revs(it, 'task.cancel')).toEqual([7, 8]));
  });
});

const ACTIONS: [string, string, TaskDetail, Partial<TaskDetail>][] = [
  ['task.done', 'Done', CHECKED, { status: 'cancelled' }],
  ['task.start', 'Start #2', CHECKED, { status: 'done' }],
  ['task.stop', 'Stop #2', RUNNING, { status: 'pending', active_since: null }],
  ['task.reopen', 'Reopen', CLOSED, { status: 'cancelled' }],
];

describe.each(ACTIONS)('%s', (method, name, before, other) => {
  it.each<[string, Partial<TaskDetail>]>([
    ['the status', other],
    ['the claim', { claimed_by: 'builder-2' }],
  ])('is refused when %s changed meanwhile, and is not sent again', async (_what, change) => {
    const it = await race(method, press(name), before, change);
    expect(await within(pane()).findByRole('alert')).toHaveTextContent(`conflict ${MOVED}`);
    expect(revs(it, method)).toEqual([7]);
  });

  it.each([TITLE, ...BESIDE])('goes ahead over %s', async (_what, change) => {
    const it = await race(method, press(name), before, change);
    await waitFor(() => expect(revs(it, method)).toEqual([7, 8]));
    expect(within(pane()).queryByRole('alert')).toBeNull();
  });
});

describe('the mark of a check', () => {
  const mark = press('Mark passed: it loads');

  it.each<[string, Partial<TaskDetail>]>([TITLE, ...BESIDE, ['the status', { status: 'active', active_since: EPOCH }]])('goes ahead over %s', async (_what, change) => {
    const it = await race('check.set', mark, CHECKED, change);
    await waitFor(() => expect(revs(it, 'check.set')).toEqual([7, 8]));
  });

  it('is refused when that check changed', async () => {
    const it = await race('check.set', mark, CHECKED, { checks: [check('c1', 'it loads', 'failed')] });
    expect(await within(pane()).findByRole('alert')).toHaveTextContent(`conflict ${MOVED}`);
    expect(revs(it, 'check.set')).toEqual([7]);
  });
});

describe('without the pane', () => {
  const ROW = { short_id: 1, title: 'Write the guide', status: 'active', active_since: EPOCH, claimed_by: null, _rev: 7 };

  /** Decide on #1 from the list or the sidebar; it was claimed meanwhile. */
  async function claimed(method: string, decide: (it: Harness) => Promise<void>): Promise<Harness> {
    const { script } = daemon({
      'task.list': taskList([taskRow(ROW)]),
      'task.get': taskDetail({ ...ROW, claimed_by: 'builder-2', _rev: 8 }),
      [method]: fails('conflict', MOVED),
    });
    const it = await live(script, '#/tasks');
    await decide(it);
    return it;
  }

  it.each<[string, string, (it: Harness) => Promise<void>]>([
    ['the running card', 'task.stop', ({ user }) => user.click(screen.getByRole('button', { name: 'Stop #1' }))],
    ['a key on the row', 'task.done', async ({ user, store }) => {
      // Selected, and the row still as the list had it: no event came for the claim.
      act(() => store.setRoute({ sel: 1 }));
      document.querySelector<HTMLElement>('[data-short-id="1"]')!.focus();
      await user.keyboard('d');
    }],
  ])('%s says on the screen what was refused, until it is dismissed', async (_what, method, decide) => {
    const it = await claimed(method, decide);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('a change to #1 “Write the guide”');
    expect(alert).toHaveTextContent(`conflict ${MOVED}`);
    expect(revs(it, method)).toEqual([7]);
    await it.user.click(within(alert).getByRole('button', { name: /^Dismiss/ }));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

it('the dashboard asks for the revision that its running card stops', async () => {
  const it = await live(daemon().script, '#/dashboard');
  await waitFor(() => expect(calls(it, 'task.list')).toContainEqual(expect.objectContaining({ fields: expect.arrayContaining(['_rev', 'claimed_by']) })));
});
