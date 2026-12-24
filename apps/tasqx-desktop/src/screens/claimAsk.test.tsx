import { act, screen, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { button, calls, changed, composer, daemon, DETAIL, EPOCH, open, pane } from '../test/pane';
import { EDIT_CAPABILITIES, fails, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/** Going ahead on a task that somebody else has claimed: asked first, by the name of who has it (D376, task #307). */

const HELD: TaskDetail = { ...DETAIL, claimed_by: 'builder-2', claim_expires: '2099-01-01T09:30:00.000Z' };
const RUNNING: TaskDetail = { ...HELD, status: 'active', active_since: EPOCH };
const TERMINAL = /conflict|force|holder|actor|expected|tasqx|--/;

interface Sent {
  expected_rev?: number;
  force_claim?: boolean;
}

/** What the daemon does with a press: the revision first, then the claim (D236). */
function decide(task: TaskDetail, { expected_rev, force_claim }: Sent): unknown {
  if (expected_rev !== task._rev) return fails('conflict', 'expected_rev is behind: re-read with `tasqx show 2`', { expected: expected_rev, current: task._rev });
  if (task.claimed_by != null && task.claimed_by !== 'user' && force_claim !== true) {
    return fails('conflict', `#2 is claimed by ${task.claimed_by}; or force_claim:true (--force-claim)`, { claimed_by: task.claimed_by, claim_expires: task.claim_expires });
  }
  return { short_id: task.short_id };
}

/** A daemon that has `task` as #2 and minds its claim. */
function guarded(task: TaskDetail, overrides: Script = {}) {
  const made = daemon(overrides);
  made.server.task = task;
  for (const method of ['task.done', 'task.start', 'task.stop', 'task.cancel']) {
    made.script[method] = (params: Record<string, unknown>) => decide(made.server.task, params);
  }
  return made;
}

const question = () => within(pane()).findByRole('group', { name: /is working on/ });
const noQuestion = () => waitFor(() => expect(screen.queryByRole('group', { name: /is working on/ })).toBeNull());

const PRESSES: [method: string, name: string, task: TaskDetail, words: [asks: string, yes: string]][] = [
  ['task.done', 'Done', HELD, ['Mark it done anyway?', 'Mark it done']],
  ['task.start', 'Start #2', HELD, ['Start it anyway?', 'Start it']],
  ['task.stop', 'Stop #2', RUNNING, ['Stop it anyway?', 'Stop it']],
];

describe.each(PRESSES)('%s on a task that builder-2 has', (method, name, task, [asks, yes]) => {
  it('asks by the name of the holder, in plain words, and overrides nothing yet', async () => {
    const it = await open(guarded(task).script);
    await it.user.click(button(name));
    const ask = await question();
    expect(ask).toHaveTextContent(`builder-2 is working on this task. ${asks}`);
    expect(pane()).not.toHaveTextContent(TERMINAL);
    expect(within(pane()).queryByRole('alert')).toBeNull();
    expect(calls(it, method)).toEqual([{ ref: 'uuid-2', expected_rev: 7 }]);
    expect(within(ask).getByRole('button', { name: 'Leave it' })).toHaveFocus();
  });

  it('sends nothing more when it is left, and gives the focus back', async () => {
    const it = await open(guarded(task).script);
    await it.user.click(button(name));
    await it.user.click(within(await question()).getByRole('button', { name: 'Leave it' }));
    await noQuestion();
    expect(button(name)).toHaveFocus();
    expect(calls(it, method)).toHaveLength(1);
  });

  it('goes ahead on the yes, for this action and this revision only', async () => {
    const it = await open(guarded(task).script);
    await it.user.click(button(name));
    await it.user.click(within(await question()).getByRole('button', { name: yes }));
    await waitFor(() => expect(calls(it, method)).toHaveLength(2));
    expect(calls(it, method)[1]).toEqual({ ref: 'uuid-2', expected_rev: 7, force_claim: true });
    await noQuestion();
    // The next press is another action: it is asked about again.
    await it.user.click(button(name));
    await question();
    expect(calls(it, method)[2]).toEqual({ ref: 'uuid-2', expected_rev: 7 });
  });
});

describe('while the question is open', () => {
  /** Done is asked about, `change` happens, and the reader says yes. */
  async function yesAfter(change: Partial<TaskDetail>): Promise<Harness> {
    const { script, server } = guarded(HELD);
    const it = await open(script);
    await it.user.click(button('Done'));
    const ask = await question();
    server.task = { ...HELD, ...change, _rev: 8 };
    await it.user.click(within(ask).getByRole('button', { name: 'Mark it done' }));
    await waitFor(() => expect(calls(it, 'task.done').length).toBeGreaterThan(1));
    return it;
  }
  const sent = (it: Harness) => calls(it, 'task.done').map((params) => (params as Sent).expected_rev);

  it('a claim that changed hands is not overridden: it asks again, by the new name', async () => {
    const it = await yesAfter({ claimed_by: 'builder-3' });
    await waitFor(async () => expect(await question()).toHaveTextContent('builder-3 is working on this task.'));
    expect(sent(it)).toEqual([7, 7]);
    await it.user.click(button('Mark it done'));
    await waitFor(() => expect(calls(it, 'task.done').at(-1)).toEqual({ ref: 'uuid-2', expected_rev: 8, force_claim: true }));
  });

  it.each<[string, Partial<TaskDetail>]>([
    ['the claim was let go', { claimed_by: null }],
    ['only a tag was added', { tags: ['new'] }],
  ])('it goes ahead when %s', async (_what, change) => {
    const it = await yesAfter(change);
    await waitFor(() => expect(sent(it)).toEqual([7, 7, 8]));
    await noQuestion();
    expect(within(pane()).queryByRole('alert')).toBeNull();
  });

  it('a task that was closed is left as it is, and that is said', async () => {
    const it = await yesAfter({ status: 'done', claimed_by: null });
    expect(await within(pane()).findByRole('alert')).toHaveTextContent('Not marked done: it is done already');
    expect(sent(it)).toEqual([7, 7]);
  });
});

it('does not take the focus from who went on to type', async () => {
  const it = await open(guarded(HELD).script);
  const press = button('Done');
  await it.user.click(composer());
  act(() => press.click());
  await question();
  expect(composer()).toHaveFocus();
});

it('asks nothing of a daemon that cannot go ahead over a claim', async () => {
  const { script } = guarded(HELD);
  script['core.capabilities'] = { ...EDIT_CAPABILITIES, params: { ...EDIT_CAPABILITIES.params, 'task.done': ['ref', 'expected_rev'] } };
  const it = await open(script);
  await it.user.click(button('Done'));
  expect(await within(pane()).findByRole('alert')).toHaveTextContent('#2 is claimed by builder-2');
  await noQuestion();
});

describe('Cancel', () => {
  async function asked(task: TaskDetail): Promise<{ it: Harness; ask: HTMLElement; server: { task: TaskDetail } }> {
    const { script, server } = guarded(task);
    const it = await open(script);
    await it.user.click(button('More actions for #2'));
    await it.user.click(within(pane()).getByRole('menuitem', { name: 'Cancel task…' }));
    return { it, ask: within(pane()).getByRole('group', { name: 'Cancel #2' }), server };
  }

  it('names the holder in the one question it asks, and a yes to that goes ahead', async () => {
    const { it, ask } = await asked(HELD);
    expect(ask).toHaveTextContent('builder-2 is working on this task. Cancel #2 anyway?');
    await it.user.click(within(ask).getByRole('button', { name: 'Cancel task' }));
    await waitFor(() => expect(calls(it, 'task.cancel')).toEqual([{ ref: 'uuid-2', expected_rev: 7, force_claim: true }]));
  });

  it('is asked again when the claim changed hands under it', async () => {
    const { it, ask, server } = await asked(HELD);
    server.task = { ...HELD, claimed_by: 'builder-3', _rev: 8 };
    changed(it);
    expect(await within(ask).findByRole('alert')).toHaveTextContent('It changed while you were reading.');
    expect(ask).toHaveTextContent('builder-3 is working on this task.');
    expect(calls(it, 'task.cancel')).toEqual([]);
  });

  it.each([null, 'user'])('overrides nothing where nobody else has it (%s)', async (holder) => {
    const { it, ask } = await asked({ ...HELD, claimed_by: holder });
    expect(ask).not.toHaveTextContent('is working on');
    await it.user.click(within(ask).getByRole('button', { name: 'Cancel task' }));
    await waitFor(() => expect(calls(it, 'task.cancel')).toEqual([{ ref: 'uuid-2', expected_rev: 7 }]));
  });
});

describe('without the pane', () => {
  const ROW = { short_id: 2, title: 'Ship the pricing page', status: 'active', active_since: EPOCH, claimed_by: 'builder-2', _rev: 7 };

  async function onTasks(): Promise<Harness> {
    const { script } = guarded(taskDetail(ROW), { 'task.list': taskList([taskRow(ROW)]) });
    return live(script, '#/tasks');
  }
  const over = () => screen.findByRole('group', { name: 'builder-2 is working on #2 “Ship the pricing page”' });

  it('a key on the row asks over the screen, Esc leaves it, and the row has the focus again', async () => {
    const it = await onTasks();
    act(() => it.store.setRoute({ sel: 2 }));
    const row = document.querySelector<HTMLElement>('[data-short-id="2"]')!;
    row.focus();
    await it.user.keyboard('d');
    const ask = await over();
    expect(ask).toHaveTextContent('builder-2 is working on #2 “Ship the pricing page”. Mark it done anyway?');
    // A letter in the question is no command for the row behind it.
    await it.user.keyboard('d');
    expect(calls(it, 'task.done')).toHaveLength(1);
    await it.user.keyboard('{Escape}');
    await noQuestion();
    expect(row).toHaveFocus();
  });

  it('the running card asks over the screen and stops on the yes', async () => {
    const it = await onTasks();
    const stop = screen.getByRole('button', { name: 'Stop #2' });
    await it.user.click(stop);
    await it.user.click(within(await over()).getByRole('button', { name: 'Stop it' }));
    await waitFor(() => expect(calls(it, 'task.stop').at(-1)).toEqual({ ref: 'uuid-2', expected_rev: 7, force_claim: true }));
    await noQuestion();
    expect(stop).toHaveFocus();
  });
});
