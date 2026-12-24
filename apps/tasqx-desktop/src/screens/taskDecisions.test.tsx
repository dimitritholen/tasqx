import { act, screen, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { button, calls, check, daemon, DETAIL, EPOCH, held, note, open, pane } from '../test/pane';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';

/** What another client does to a task while a decision on it is on its way, and which of that refuses it (D368, task #276). */

/** What the daemon says to a revision that is behind: advice for a terminal, which nothing here repeats (#306). */
const MOVED = fails('conflict', 'expected_rev 7 but task is at rev 8: re-read with `tasqx show 2 --json` and retry with --expected-rev 8', { expected: 7, current: 8 });
const TERMINAL = /conflict|\brev\b|expected|tasqx|--/;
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
  await wire.release(MOVED);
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

const ACTIONS: [string, string, change: [before: TaskDetail, after: Partial<TaskDetail>], said: [not: string, status: string]][] = [
  ['task.done', 'Done', [CHECKED, { status: 'cancelled' }], ['Not marked done', 'it is cancelled already']],
  ['task.start', 'Start #2', [CHECKED, { status: 'done' }], ['Not started', 'it is done already']],
  ['task.stop', 'Stop #2', [RUNNING, { status: 'pending', active_since: null }], ['Not stopped', 'it is not running any more']],
  ['task.reopen', 'Reopen', [CLOSED, { status: 'pending' }], ['Not reopened', 'it is open again']],
];

describe.each(ACTIONS)('%s', (method, name, [before, other], [not, status]) => {
  it.each<[string, Partial<TaskDetail>, string]>([
    ['the status', other, `${status}.`],
    ['both', { ...other, claimed_by: 'builder-2' }, `${status}, and builder-2 has claimed it.`],
  ])('is refused when %s changed meanwhile, says so, and is not sent again', async (_what, change, why) => {
    const it = await race(method, press(name), before, change);
    const alert = await within(pane()).findByRole('alert');
    expect(alert.textContent).toBe(`${not}: ${why}`);
    expect(revs(it, method)).toEqual([7]);
  });

  // Only the claim stands in the way: that is the reader's to decide (D376).
  it('asks when somebody claimed it meanwhile, and is not sent again', async () => {
    const it = await race(method, press(name), before, { claimed_by: 'builder-2' });
    if (method === 'task.reopen') expect(await within(pane()).findByRole('alert')).toHaveTextContent('Not reopened: builder-2 has claimed it.');
    else expect(await within(pane()).findByRole('group', { name: 'builder-2 is working on this task' })).toBeInTheDocument();
    expect(revs(it, method)).toEqual([7]);
  });

  it.each([TITLE, ...BESIDE])('goes ahead over %s', async (_what, change) => {
    const it = await race(method, press(name), before, change);
    await waitFor(() => expect(revs(it, method)).toEqual([7, 8]));
    expect(within(pane()).queryByRole('alert')).toBeNull();
  });
});

it.each<[string, Partial<TaskDetail>, Partial<TaskDetail>, string]>([
  ['started', {}, { status: 'active', active_since: EPOCH }, 'it is running now'],
  ['parked', {}, { status: 'backlog' }, 'its status is backlog now'],
  ['let go of', { claimed_by: 'builder-1' }, {}, 'the claim of builder-1 has ended. Press it again if you still want to'],
])('Done on a task that was %s meanwhile says that', async (_what, was, is, why) => {
  await race('task.done', press('Done'), { ...CHECKED, ...was }, { claimed_by: null, ...is });
  expect(await within(pane()).findByRole('alert')).toHaveTextContent(`Not marked done: ${why}.`);
});

it('says that it changed when what changed cannot be read', async () => {
  const { script } = daemon({ 'task.done': MOVED });
  const it = await open(script);
  it.transport.script['task.get'] = fails('internal', 'disk I/O error');
  await press('Done')(it);
  const alert = await within(pane()).findByRole('alert');
  expect(alert).toHaveTextContent('Not marked done: it changed since you saw it.');
  expect(alert).not.toHaveTextContent(TERMINAL);
});

it.each([
  ['another conflict', fails('conflict', '#2 is blocked by #4', { blocked_by: [4] })],
  ['another error', fails('internal', 'disk I/O error')],
])('%s keeps its code and message', async (_what, failure) => {
  const it = await open(daemon({ 'task.done': failure }).script);
  await press('Done')(it);
  expect(await within(pane()).findByRole('alert')).toHaveTextContent(`${failure.code} ${failure.message}`);
});

describe('the mark of a check', () => {
  const mark = press('Mark passed: it loads');

  it.each<[string, Partial<TaskDetail>]>([TITLE, ...BESIDE, ['the status', { status: 'active', active_since: EPOCH }]])('goes ahead over %s', async (_what, change) => {
    const it = await race('check.set', mark, CHECKED, change);
    await waitFor(() => expect(revs(it, 'check.set')).toEqual([7, 8]));
  });

  it('is refused when that check changed', async () => {
    const it = await race('check.set', mark, CHECKED, { checks: [check('c1', 'it loads', 'failed')] });
    const alert = await within(pane()).findByRole('alert');
    expect(alert).toHaveTextContent('It changed since you saw it. This is how it is now.');
    expect(alert).not.toHaveTextContent(TERMINAL);
    expect(revs(it, 'check.set')).toEqual([7]);
  });
});

describe('without the pane', () => {
  const ROW = { short_id: 1, title: 'Write the guide', status: 'active', active_since: EPOCH, claimed_by: null, _rev: 7 };

  /** Decide on #1 from the list or the sidebar; it was cancelled meanwhile. */
  async function cancelled(method: string, decide: (it: Harness) => Promise<void>): Promise<Harness> {
    const { script } = daemon({
      'task.list': taskList([taskRow(ROW)]),
      'task.get': taskDetail({ ...ROW, status: 'cancelled', active_since: null, _rev: 8 }),
      [method]: MOVED,
    });
    const it = await live(script, '#/tasks');
    await decide(it);
    return it;
  }

  it.each<[string, string, string, (it: Harness) => Promise<void>]>([
    ['the running card', 'task.stop', 'Not stopped', ({ user }) => user.click(screen.getByRole('button', { name: 'Stop #1' }))],
    ['a key on the row', 'task.done', 'Not marked done', async ({ user, store }) => {
      // Selected, and the row still as the list had it: no event came for the change.
      act(() => store.setRoute({ sel: 1 }));
      document.querySelector<HTMLElement>('[data-short-id="1"]')!.focus();
      await user.keyboard('d');
    }],
  ])('%s says on the screen what was refused, until it is dismissed', async (_what, method, not, decide) => {
    const it = await cancelled(method, decide);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('a change to #1 “Write the guide”');
    expect(alert).toHaveTextContent(`${not}: it is cancelled already.`);
    expect(alert).not.toHaveTextContent(TERMINAL);
    expect(revs(it, method)).toEqual([7]);
    await it.user.click(within(alert).getByRole('button', { name: /^Dismiss/ }));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('beside a pane that has #2 and shows no refusal of a press on it', () => {
  /** Stop #2 on the running card, with the pane as `look` leaves it; it was cancelled meanwhile. */
  async function stopBeside(look: (it: Harness) => Promise<void>): Promise<HTMLElement> {
    const { script, server } = daemon({ 'task.list': taskList([taskRow({ short_id: 2, status: 'active', active_since: EPOCH })]), 'task.stop': MOVED });
    server.task = RUNNING;
    const it = await open(script);
    await look(it);
    server.task = { ...RUNNING, status: 'cancelled', active_since: null, _rev: 8 };
    const card = screen.getAllByRole('button', { name: 'Stop #2' }).find((each) => !pane().contains(each))!;
    await it.user.click(card);
    return screen.findByText(/^Refused: a change to #2/);
  }

  it('while it is edited', async () => {
    const said = await stopBeside(press('Edit'));
    expect(said.closest('[role="alert"]')).toHaveTextContent('Not stopped: it is cancelled already.');
  });

  it('while an annotation of it is open in Memory', async () => {
    const said = await stopBeside(async ({ store }) => {
      window.location.hash = '#/memory';
      await screen.findByRole('heading', { level: 1, name: 'Memory' });
      await act(async () => void (await store.selectMemoryAnnotation('n1', 2)));
    });
    expect(pane()).not.toContainElement(said);
  });
});

it('the dashboard asks for the revision that its running card stops', async () => {
  const it = await live(daemon().script, '#/dashboard');
  await waitFor(() => expect(calls(it, 'task.list')).toContainEqual(expect.objectContaining({ fields: expect.arrayContaining(['_rev', 'claimed_by']) })));
});
