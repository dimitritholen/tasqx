import { act, fireEvent, screen, within } from '@testing-library/react';

import { held } from '../test/pane';
import { fails, taskList } from '../test/scripted';
import { bulks, click, count, inPane, keys, many, pane, pause, question, readsOfAll, row, selected, selecting } from '../test/selecting';
import type { Server } from '../test/selecting';
import type { Harness } from '../test/harness';

/** Where a selection is between one task and an answer: being read, held, asked about (D397). */

/** Ctrl+A on row 1, whose answer waits. */
async function reading(hash = '#/tasks?sel=1', before?: (it: Harness) => Promise<void>) {
  const made = await selecting(many(3), hash);
  await before?.(made.it);
  const list = made.it.transport.script['task.list'] as (params: Record<string, unknown>) => unknown;
  const answer = held();
  let isAsked = false;
  // Only this one read waits: those after it are of what is shown then.
  made.it.transport.script['task.list'] = (params: Record<string, unknown>) => {
    if (isAsked || params['limit'] !== 10_000) return list(params);
    isAsked = true;
    return answer.answer();
  };
  if (before === undefined) act(() => row(1).focus());
  await keys(made.it, '{Control>}a{/Control}');
  const release = async (answered = list({ filter: '@working', limit: 10_000 })) => {
    made.it.transport.script['task.list'] = list;
    await answer.release(answered);
    await pause();
  };
  return { ...made, release };
}

const elsewhere = ({ it, server }: { it: Harness; server: Server }, id: number) => {
  server.rows = server.rows.filter((each) => each.short_id !== id);
  act(() => it.transport.pushEvent({ op: 'done', entity: 'task', entity_id: `uuid-${id}`, short_id: id, _rev: 2 }));
};

describe('while Ctrl+A is still being read', () => {
  it('d and s do nothing to the open row', async () => {
    const { it, release } = await reading();
    expect(screen.getByTestId('selection-count')).toHaveTextContent('Selecting all…');
    await keys(it, 'd');
    await keys(it, 's');
    expect(it.transport.countOf('task.done') + it.transport.countOf('task.start')).toBe(0);
    await release();
    expect(count()).toBe('All 3 selected');
    await keys(it, 'd');
    expect(question()).toHaveTextContent('Mark 3 tasks done?');
  });

  it('Escape drops it, and leaves the filter and what was selected before', async () => {
    const { it, release } = await reading('#/tasks?filter=all&sel=1');
    await keys(it, '{Escape}');
    expect(count()).toBe('');
    await release();
    expect(selected()).toEqual([1]);
    expect(count()).toBe('');
    expect(window.location.hash).toContain('filter=all');
  });

  it('the pane waits too, so no button of the one task is left to press', async () => {
    const { it, release } = await reading('#/tasks?sel=1', async (made) => {
      await made.user.keyboard('i');
      await pause();
      act(() => inPane(/^Done/).focus());
    });
    expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('Selecting all…');
    expect(within(pane()).queryByRole('button', { name: /^Done/ })).toBeNull();
    await keys(it, '{Enter}');
    expect(it.transport.countOf('task.done')).toBe(0);
    await release();
    expect(inPane(/^Done/)).toBeVisible();
  });

  it('the pane waits also when nothing was selected before', async () => {
    await reading('#/tasks', async (made) => void (await made.user.keyboard('i')));
    expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('Selecting all…');
  });

  it('nothing else changes a task either, and that is said', async () => {
    const { it, release } = await reading();
    for (const change of [() => it.store.task.press(many(1)[0]!, 'task.stop'), () => it.store.task.steps.undo(), () => it.store.task.steps.redo()]) await act(async () => void (await change()));
    expect(it.transport.countOf('task.stop') + it.transport.countOf('event.revert') + it.transport.countOf('event.redo')).toBe(0);
    expect(screen.getAllByText(/Tasks are still being selected, so nothing was changed/).length).toBeGreaterThan(0);
    await release();
    await act(async () => void (await it.store.task.steps.undo()));
    expect(it.transport.countOf('event.revert')).toBe(1);
  });

  it.each(['filter=%2Bweb&sel=1', 'sort=due&sel=1'])('another view (%s) drops it, and what was selected before is held to that view', async (view) => {
    const { server, release } = await reading();
    server.rows = many(3).map((each) => ({ ...each, tags: each.short_id === 1 ? ['web'] : [] }));
    act(() => void (window.location.hash = `#/tasks?${view}`));
    await pause();
    // The one task that the view before had, which this one does not have.
    await release(taskList([many(3)[2]!]));
    expect(window.location.hash).toContain('sel=1');
    expect(selected()).toEqual([1]);
  });

  it('several that were selected before lose what is not in the new view', async () => {
    const { server, release } = await reading('#/tasks?sel=1', async (made) => {
      await click(made, 2, 'Control');
      await click(made, 3, 'Control');
    });
    server.rows = many(3).map((each) => ({ ...each, tags: each.short_id === 2 ? [] : ['web'] }));
    act(() => void (window.location.hash = '#/tasks?filter=%2Bweb&sel=1'));
    await pause();
    expect(count()).toBe('All 2 selected');
    await release();
    expect(selected()).toEqual([1, 3]);
    expect(count()).toBe('All 2 selected');
  });

  it('the strip says only what Escape does', async () => {
    await reading();
    expect(screen.getByTestId('key-strip').querySelector('.keystrip-keys')).toHaveTextContent(/^Escstop selecting$/);
  });

  it('a list that never ends is said to be unreadable, and nothing of it is selected', async () => {
    const { it } = await selecting(many(3));
    const list = it.transport.script['task.list'] as (params: Record<string, unknown>) => object;
    it.transport.script['task.list'] = (params: Record<string, unknown>) => (params['limit'] === 10_000 ? { ...list(params), next_offset: 0 } : list(params));
    act(() => row(1).focus());
    await keys(it, '{Control>}a{/Control}');
    expect(selected()).toEqual([1]);
    expect(screen.getByText(/The list could not be read to its end/)).toBeVisible();
  });

  it('a read that fails ends it too: d is of the row again', async () => {
    const { it } = await selecting(many(3));
    const list = it.transport.script['task.list'] as (params: Record<string, unknown>) => unknown;
    it.transport.script['task.list'] = (params: Record<string, unknown>) => (params['limit'] === 10_000 ? fails('internal', 'no answer') : list(params));
    act(() => row(1).focus());
    await keys(it, '{Control>}a{/Control}');
    expect(count()).toBe('');
    await keys(it, 'd');
    expect(it.transport.countOf('task.done')).toBe(1);
  });
});

it('a d that is held down is one press: its repeat does nothing to a row', async () => {
  const { it } = await selecting(many(3));
  act(() => row(1).focus());
  for (const key of ['d', 's']) fireEvent.keyDown(row(1), { key, repeat: true });
  await pause();
  expect(it.transport.countOf('task.done') + it.transport.countOf('task.start')).toBe(0);
});

it('Escape under a question goes back to the selection, wherever the focus is, and the strip names nothing else', async () => {
  const { it } = await selecting(many(3));
  await click(it, 2, 'Control');
  await keys(it, 'd');
  expect(question()).toBeVisible();
  expect(screen.getByTestId('key-strip').querySelector('.keystrip-keys')).toHaveTextContent(/^Escclose the question$/);
  act(() => row(2).focus());
  await keys(it, '{Escape}');
  expect(within(pane()).queryByRole('group', { name: /tasks/ })).toBeNull();
  expect(count()).toBe('2 selected');
});

it.each([
  ['no task with id uuid-2', { id: 'uuid-2' }],
  ['no task with short_id 2', { short_id: 2 }],
])('a task that is gone (%s) is named as it was, and never by its id', async (message, data) => {
  const { it } = await selecting(many(3));
  await click(it, 2, 'Control');
  await click(it, 3, 'Control');
  await keys(it, 'd');
  it.transport.script['task.bulk'] = () => fails('not_found', 'nothing was changed: …', { refused: [{ short_id: null, code: 'not_found', message, data }] });
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(question()).toHaveTextContent('This one refuses: no longer there.#2Task 2');
  expect(question()).not.toHaveTextContent('uuid');
});

it('the key strip says what the keys do with several, and Esc is the same with the pane open and the focus in it', async () => {
  const { it } = await selecting(many(3));
  const strip = () => screen.getByTestId('key-strip');
  expect(strip()).toHaveTextContent('start/stop row');
  await click(it, 2, 'Control');
  await it.user.click(screen.getByRole('button', { name: 'Change the 2 selected tasks' }));
  expect(strip()).toHaveTextContent('dcomplete the selection');
  expect(strip()).toHaveTextContent('Escclear the selection');
  expect(strip()).not.toHaveTextContent('start/stop');
  expect(strip()).not.toHaveTextContent('close pane');
  act(() => inPane(/^Done/).focus());
  await keys(it, '{Escape}');
  expect(selected()).toEqual([1]);
  expect(pane()).toBeVisible();
  expect(strip()).toHaveTextContent('Escclose pane');
});

it('a selection without an open task is enough for the pane', async () => {
  const { it } = await selecting(many(3), '#/tasks');
  act(() => row(2).focus());
  await keys(it, '{Control>}a{/Control}');
  await it.user.click(screen.getByRole('button', { name: 'Change the 3 selected tasks' }));
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('3 tasks selected');
  // The strip names d, so it asks from the button that was just pressed too.
  await keys(it, 'd');
  expect(question()).toHaveTextContent('Mark 3 tasks done?');
  await it.user.click(inPane('Close pane'));
  act(() => row(2).focus());
  await keys(it, 'd');
  expect(question()).toHaveTextContent('Mark 3 tasks done?');
});

it('the one that is left after the open one is taken out is the open task', async () => {
  const { it, server } = await selecting(many(3));
  server.against.set(1, { message: 'cannot complete #1: blocked by #9' });
  await click(it, 2, 'Control');
  act(() => row(2).focus());
  await keys(it, 'd');
  const asked = bulks(it, true).length;
  await it.user.click(inPane('Take #1 out of the selection'));
  await pause();
  expect(selected()).toEqual([2]);
  expect(window.location.hash).toContain('sel=2');
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('Task 2');
  expect(bulks(it, true)).toHaveLength(asked);
});

it('closing the pane ends the question, and the selection follows the list again', async () => {
  const made = await selecting(many(3));
  const { it } = made;
  await click(it, 2, 'Control');
  await click(it, 3, 'Control');
  act(() => row(3).focus());
  await keys(it, 'd');
  await it.user.click(inPane('Close pane'));
  await pause();
  elsewhere(made, 2);
  await pause(400);
  expect(selected()).toEqual([1, 3]);
  await it.user.click(screen.getByRole('button', { name: 'Change the 2 selected tasks' }));
  expect(within(pane()).queryByRole('group', { name: /tasks/ })).toBeNull();
});

it('a yes that is refused is told, also when only one task is left to ask about', async () => {
  const made = await selecting(many(2));
  const { it } = made;
  await click(it, 2, 'Control');
  act(() => row(2).focus());
  await keys(it, 'd');
  // Refused by its revision, and by then no longer in the list.
  const run = it.transport.script['task.bulk'] as (params: Record<string, unknown>) => unknown;
  it.transport.script['task.bulk'] = (params: Record<string, unknown>) => {
    made.server.rows = made.server.rows.map((each) => (each.short_id === 2 ? { ...each, _rev: 2 } : each));
    const answer = run(params);
    made.server.rows = made.server.rows.slice(0, 1);
    return answer;
  };
  await it.user.click(inPane('Mark done'));
  await pause();
  expect(selected()).toEqual([1]);
  expect(screen.getByText('Nothing was changed. #2 “Task 2”: changed just now.')).toBeVisible();
  expect(readsOfAll(it).length).toBeGreaterThan(0);
  // The next question starts clean.
  fireEvent.click(screen.getByRole('button', { name: 'Dismiss this message' }));
  expect(screen.queryByText(/Nothing was changed/)).toBeNull();
});
