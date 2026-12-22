import { act, screen, waitFor, within } from '@testing-library/react';

import { everything, LOADED } from '../test/everything';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { bringBack, cutOff, tick, visit } from '../test/offline';
import { memoryDoc, memoryListRow, taskDetail, taskList, taskRow } from '../test/scripted';

/** Offline, an item that was not read says so in its pane, and is read once the daemon is back (#299). */

const LATER = 'It was not read before tasqx went away. It loads once tasqx is back.';
const pane = () => within(screen.getByRole('complementary', { name: 'Inspector' }));

const TASKS = everything({
  'task.list': taskList([taskRow({ short_id: 2, title: 'Ship the pricing page' }), taskRow({ short_id: 3, title: 'Write the copy' })]),
  'task.get': ({ ref }: Record<string, unknown>) =>
    String(ref).includes('3') ? taskDetail({ short_id: 3, title: 'Write the copy' }) : taskDetail({ short_id: 2, title: 'Ship the pricing page' }),
});
const DOCS = everything({
  'memory.list': { count: 2, total: 2, next_offset: null, docs: [memoryListRow({ id: 'd1', title: 'Runbook' }), memoryListRow({ id: 'd2', title: 'Style guide' })] },
  'memory.get': ({ id }: Record<string, unknown>) => memoryDoc({ id: String(id), title: id === 'd2' ? 'Style guide' : 'Runbook', body: `The text of ${String(id)}.` }),
});

async function offline(script: typeof TASKS, hash: string, loaded: () => Promise<unknown>): Promise<Harness> {
  const it = await live(script, hash, { pane: 'open' });
  await loaded();
  await tick();
  return it;
}

describe('a task that was not read', () => {
  it('says so instead of a skeleton, and loads by itself', async () => {
    const it = await offline(TASKS, '#/tasks?sel=2', LOADED.tasks);
    await cutOff(it);
    expect(pane().getByRole('heading', { name: 'Ship the pricing page' })).toBeInTheDocument();
    await visit('#/tasks?sel=3');
    expect(pane().getByText('#3 is not loaded')).toBeInTheDocument();
    expect(pane().getByText(LATER)).toBeInTheDocument();
    expect(document.querySelector('.task-pane')).not.toHaveAttribute('aria-busy');
    // What was read is still there to go back to.
    await visit('#/tasks?sel=2');
    expect(pane().getByRole('heading', { name: 'Ship the pricing page' })).toBeInTheDocument();
    await visit('#/tasks?sel=3');
    await bringBack(it);
    expect(await pane().findByRole('heading', { name: 'Write the copy' })).toBeInTheDocument();
    expect(pane().queryByText(LATER)).toBeNull();
    await it.controller.stop();
  });

  it('says so too when a chart asked for it, not the refusal of a read that never left', async () => {
    const it = await offline(TASKS, '#/charts', LOADED.charts);
    await cutOff(it);
    await act(async () => void (await it.store.selectTask(3)));
    expect(pane().getByText(LATER)).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('core.capabilities');
    await it.controller.stop();
  });
});

describe('a result of Memory that was not read', () => {
  it('says so, and not that the app asked too early', async () => {
    const it = await offline(DOCS, '#/memory', LOADED.memory);
    await it.user.click(screen.getByText('Runbook'));
    expect(await pane().findByText('The text of d1.')).toBeInTheDocument();
    await cutOff(it);
    // Pressed again, what was read stays.
    await it.user.click(within(screen.getByRole('grid')).getByText('Runbook'));
    expect(pane().getByText('The text of d1.')).toBeInTheDocument();
    it.transport.clearCalls();
    await it.user.click(screen.getByText('Style guide'));
    expect(pane().getByText('This result is not loaded')).toBeInTheDocument();
    expect(pane().getByText(LATER)).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('core.capabilities');
    expect(pane().queryByText('The text of d1.')).toBeNull();
    await bringBack(it);
    expect(await pane().findByText('The text of d2.')).toBeInTheDocument();
    await it.controller.stop();
  });

  it('says so when the daemon went away during its read', async () => {
    const it = await offline(DOCS, '#/memory', LOADED.memory);
    await it.user.click(screen.getByText('Runbook'));
    await pane().findByText('The text of d1.');
    const answer = it.transport.script['memory.get'];
    it.transport.script['memory.get'] = () => new Promise(() => undefined);
    await it.user.click(screen.getByText('Style guide'));
    await cutOff(it);
    await waitFor(() => expect(pane().getByText(LATER)).toBeInTheDocument());
    it.transport.script['memory.get'] = answer!;
    await bringBack(it);
    expect(await pane().findByText('The text of d2.')).toBeInTheDocument();
    await it.controller.stop();
  });

  it('offers no older notes it cannot read', async () => {
    const task = taskDetail({ short_id: 2, title: 'Ship it', annotations: [{ id: 'a1', body: 'Seen.', created: '2026-09-19T08:00:00.000Z' }], annotations_total: 30, annotations_next_offset: 1 });
    const it = await offline(everything({ 'task.get': task }), '#/memory', LOADED.memory);
    await act(async () => void (await it.store.selectMemoryAnnotation('a1', 2)));
    expect(pane().getByRole('button', { name: 'Show older' })).toBeEnabled();
    await cutOff(it);
    expect(pane().getByRole('button', { name: 'Show older' })).toBeDisabled();
    expect(pane().getByText('Seen.')).toBeInTheDocument();
    await it.controller.stop();
  });
});
