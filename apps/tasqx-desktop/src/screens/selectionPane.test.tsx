import { act, screen, within } from '@testing-library/react';

import { EDIT_CAPABILITIES, ScriptedStep } from '../test/scripted';
import { bulks, BULK_CAPABILITIES, click, count, inPane, keys, many, pane, pause, question, refs, row, selected, selecting } from '../test/selecting';
import { held } from '../test/pane';
import { whatIsLost } from './lost';

/** What the pane does with several tasks: it shows what would happen to which, and does it in one step (D397). */

const DONE = [{ method: 'task.done', params: {} }];

/** Rows 1 to `upTo` selected, and the pane open on them. */
async function opened(total: number, upTo: number, overrides = {}) {
  const made = await selecting(many(total), '#/tasks?sel=1', overrides);
  await click(made.it, upTo, 'Shift');
  await made.it.user.click(screen.getByRole('button', { name: `Change the ${upTo} selected tasks` }));
  return made;
}

it('one button beside the count opens the pane, and an open pane changes to the selection by itself', async () => {
  const { it } = await opened(3, 2);
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('2 tasks selected');
  await click(it, 3, 'Control');
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('3 tasks selected');
  await it.user.click(screen.getByRole('button', { name: 'Clear the selection' }));
  await pause();
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('Task 1');
});

it('the question names the tasks, the yes sends the same ones, and one message has one Undo', async () => {
  const { it } = await opened(5, 3);
  await it.user.click(inPane(/^Done/));
  await pause();
  expect(bulks(it, true)).toEqual([{ tasks: refs(1, 2, 3), changes: DONE, dry_run: true }]);
  expect(question()).toHaveTextContent('Mark 3 tasks done?');
  for (const id of [1, 2, 3]) expect(question()).toHaveTextContent(`#${id}Task ${id}`);
  expect(bulks(it, false)).toEqual([]);
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(bulks(it, false)).toEqual([{ tasks: refs(1, 2, 3), changes: DONE }]);
  expect(screen.getByText('Done 3 tasks')).toBeVisible();
  expect(screen.getAllByRole('button', { name: 'Undo' })).toHaveLength(1);
  // Its focus was in the question, which is gone: keys still work.
  expect(document.activeElement).not.toBe(document.body);
  await pause(400);
  expect(count()).toBe('');
});

it('a long list is cut off with a count', async () => {
  const { it } = await opened(30, 23);
  await it.user.click(inPane('Cancel tasks'));
  await pause();
  expect(question()).toHaveTextContent('Cancel 23 tasks?');
  expect(within(question()).getAllByRole('listitem')).toHaveLength(21);
  expect(question()).toHaveTextContent('and 3 more');
});

it('a refusal says which tasks and why, there is no yes, and each can be taken out by hand', async () => {
  const { it, server } = await opened(4, 4);
  server.against.set(2, { message: 'cannot complete #2: blocked by #9 “Paint; twice”; force:true (or --force) completes it anyway and records the override' });
  server.against.set(3, { message: 'agent-7 holds a live claim', data: { claimed_by: 'agent-7' } });
  await it.user.click(inPane(/^Done/));
  await pause();
  expect(question()).toHaveTextContent('blocked by #9 “Paint; twice”');
  expect(question()).not.toHaveTextContent('force');
  expect(question()).toHaveTextContent('agent-7 is working on it');
  expect(inPane('Mark done')).toBeDisabled();
  await it.user.click(inPane('Take #2 out of the selection'));
  await pause();
  expect(selected()).toEqual([1, 3, 4]);
  expect(inPane('Mark done')).toBeDisabled();
  await it.user.click(inPane('Take #3 out of the selection'));
  await pause();
  expect(question()).toHaveTextContent('Mark 2 tasks done?');
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(bulks(it, false)).toEqual([{ tasks: refs(1, 4), changes: DONE }]);
});

it('a task that changed after the question refuses the yes: nothing is written, and it is asked again', async () => {
  const { it, server } = await opened(3, 2);
  await it.user.click(inPane(/^Done/));
  await pause();
  server.rows = server.rows.map((each) => (each.short_id === 2 ? { ...each, _rev: 2, title: 'Renamed' } : each));
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(server.rows).toHaveLength(3);
  expect(question()).toHaveTextContent('It changed while you were reading.');
  expect(question()).toHaveTextContent('#2Renamed');
  await it.user.click(inPane('I have read it'));
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(bulks(it, false).at(-1)!['tasks']).toEqual([refs(1)[0], { ref: 2, expected_rev: 2 }]);
  expect(server.rows).toHaveLength(1);
});

it('a task that changes while it is being checked is read again, and is no reason to refuse', async () => {
  const { it, server } = await opened(3, 2);
  const run = it.transport.script['task.bulk'] as (params: Record<string, unknown>) => unknown;
  let changed = false;
  it.transport.script['task.bulk'] = (params: Record<string, unknown>) => {
    if (!changed) server.rows = server.rows.map((each) => ({ ...each, _rev: 2 }));
    changed = true;
    return run(params);
  };
  await it.user.click(inPane(/^Done/));
  await pause();
  expect(bulks(it, true)).toHaveLength(2);
  expect(question()).not.toHaveTextContent('refuse');
  expect(inPane('Mark done')).toBeEnabled();
});

it('d asks about the selection and never completes one row; s does nothing', async () => {
  const { it } = await selecting(many(3));
  await click(it, 2, 'Control');
  await keys(it, 's');
  await keys(it, 'd');
  expect(question()).toHaveTextContent('Mark 2 tasks done?');
  expect(it.transport.countOf('task.done') + it.transport.countOf('task.start')).toBe(0);
});

it('choosing other tasks closes the question over the ones before, and takes no focus', async () => {
  const { it } = await opened(4, 2);
  await it.user.click(inPane('Cancel tasks'));
  await pause();
  await click(it, 4, 'Control');
  expect(within(pane()).queryByRole('group', { name: /tasks/ })).toBeNull();
  expect(row(4)).toHaveFocus();
});

it('a yes that waits for an undo is taken back with Keep', async () => {
  const undo = held();
  const { it } = await opened(3, 2, { 'event.revert': undo.answer });
  await it.user.click(inPane(/^Done/));
  await pause();
  await act(async () => void it.store.task.steps.undo());
  await it.user.click(inPane('Mark done'));
  await it.user.click(inPane('Keep them'));
  await undo.release({ step: 4, changes: [{ short_id: 9, title: 'Other', reverted: { op: 'done' }, restored: {} }] });
  expect(bulks(it, false)).toEqual([]);
});

it('the answer to a yes leaves a question that was opened after it alone, and the window knows what is out', async () => {
  const { it, server } = await opened(4, 2);
  const run = it.transport.script['task.bulk'] as (params: Record<string, unknown>) => unknown;
  const answer = held();
  it.transport.script['task.bulk'] = (params: Record<string, unknown>) => (params['dry_run'] === true ? run(params) : answer.answer());
  await it.user.click(inPane(/^Done/));
  await pause();
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(whatIsLost(it.store, it.controller.client.writesOut()).sending).toEqual([{ what: 'a change to several tasks' }]);
  await click(it, 4, 'Control');
  await it.user.click(inPane('Cancel tasks'));
  await pause();
  await answer.release(new ScriptedStep(5, { count: 2, tasks: [] }));
  expect(screen.getByText('Done 2 tasks')).toBeVisible();
  expect(question()).toHaveTextContent('Cancel 3 tasks?');
  expect(server.rows).toHaveLength(4);
});

it('the answer to Done leaves a newer question about Done for other tasks open', async () => {
  const { it } = await opened(4, 2);
  const run = it.transport.script['task.bulk'] as (params: Record<string, unknown>) => unknown;
  const answer = held();
  it.transport.script['task.bulk'] = (params: Record<string, unknown>) => (params['dry_run'] === true ? run(params) : answer.answer());
  await it.user.click(inPane(/^Done/));
  await pause();
  await it.user.click(inPane('Mark done'));
  await pause();
  await click(it, 3);
  await click(it, 4, 'Control');
  await it.user.click(inPane(/^Done/));
  await pause();
  await answer.release(new ScriptedStep(5, { count: 2, tasks: [] }));
  expect(screen.getByText('Done 2 tasks')).toBeVisible();
  expect(question()).toHaveTextContent('#3');
});

it('a daemon without task.bulk lets you select, and the pane says what to update', async () => {
  const { it } = await opened(3, 2, { 'core.capabilities': EDIT_CAPABILITIES });
  expect(pane()).toHaveTextContent('The tasqx daemon is older than this app and cannot change several tasks at once. Update tasqx and restart its daemon.');
  expect(within(pane()).queryByRole('button', { name: /^Done/ })).toBeNull();
  act(() => row(2).focus());
  await keys(it, 'd');
  expect(it.transport.countOf('task.done')).toBe(0);
  expect(BULK_CAPABILITIES.methods).toContain('task.bulk');
});
