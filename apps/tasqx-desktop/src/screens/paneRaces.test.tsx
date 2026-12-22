import { act, fireEvent, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import type { Harness } from '../test/harness';
import { button, calls, changed, check, comeBackWith, composer, daemon, DETAIL, goOffline, held, note, open, pane, title } from '../test/pane';
import { fails, graphNode, graphResult, taskDetail } from '../test/scripted';

/**
 * What happens in between (D329): while a write is out, while the reader types
 * on, and when the daemon that comes back is not the one that went.
 */

const inPane = () => within(pane());
const root = 'task:uuid-2';
const matches = () => within(inPane().getByRole('list', { name: 'Matches' }));
const DROPPED = fails('transport_unavailable', 'socket closed');

describe('a destination typed by its number', () => {
  /** #3 as it was when it was typed, and then another task with that number. */
  function reused(it: Harness): void {
    const before = it.transport.script['task.get'] as (params: Record<string, unknown>) => unknown;
    it.transport.script['task.get'] = (params: Record<string, unknown>) =>
      params['ref'] === 3 ? taskDetail({ short_id: 3, id: 'uuid-other', title: 'Not that one' }) : before(params);
  }

  it('is shown by its title and stays that task when the move is tried again', async () => {
    const { script, server } = daemon({ 'annotation.move': DROPPED });
    server.task = { ...DETAIL, annotations: [note('n1', 'first finding')], annotations_total: 1 };
    const it = await open(script);
    await it.user.click(button('Move annotation: first finding'));
    await it.user.keyboard('#3');
    expect(await inPane().findByRole('button', { name: '#3 Task 3' })).toBeInTheDocument();
    await it.user.keyboard('{Enter}');
    expect(await inPane().findByRole('alert')).toHaveTextContent('may already be saved');
    reused(it);
    it.transport.script['annotation.move'] = { to: { short_id: 4, title: 'Task 3' } };
    await it.user.click(button('Move'));
    await waitFor(() => expect(calls(it, 'annotation.move')).toHaveLength(2));
    expect(calls(it, 'annotation.move')).toEqual(Array(2).fill({ ref: 'uuid-2', annotation_id: 'n1', to: 'uuid-3' }));
  });

  it('is a uuid in the dependency too, also after the pane was closed in between', async () => {
    const { script } = daemon({ 'dependency.add': { short_id: 2 } });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('3');
    expect(await inPane().findByRole('button', { name: '#3 Task 3' })).toBeInTheDocument();
    await act(() => it.store.selectTask(1));
    reused(it);
    await act(() => it.store.selectTask(2));
    expect(matches().getByRole('button', { name: '#3 Task 3' })).toBeInTheDocument();
    await it.user.click(button('Add'));
    await waitFor(() => expect(calls(it, 'dependency.add')).toEqual([{ ref: 'uuid-2', depends_on: 'uuid-3' }]));
  });

  it('is not sent by an Enter that comes before it is known which one it is', async () => {
    const wire = held();
    const { script } = daemon({ 'dependency.add': { short_id: 2 } });
    const get = script['task.get'] as (params: Record<string, unknown>) => unknown;
    script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 3 ? wire.answer() : get(params));
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('3{Enter}');
    await waitFor(() => expect(wire.waiting()).toBe(1));
    expect(calls(it, 'dependency.add')).toEqual([]);
    await wire.release(taskDetail({ short_id: 3, title: 'Task 3' }));
    // Now it is on screen, and the next Enter is a yes to it.
    expect(matches().getByRole('button', { name: '#3 Task 3' })).toHaveFocus();
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(calls(it, 'dependency.add')).toEqual([{ ref: 'uuid-2', depends_on: 'uuid-3' }]));
  });

  it('that names nothing says so in the daemon’s words', async () => {
    const { script } = daemon();
    const get = script['task.get'] as (params: Record<string, unknown>) => unknown;
    script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 99 ? fails('not_found', 'no task with short_id 99') : get(params));
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#99');
    expect(await inPane().findByText('no task with short_id 99', { exact: false })).toBeInTheDocument();
    expect(inPane().queryByRole('button', { name: 'Add' })).toBeNull();
  });
});

describe('a linked task', () => {
  const tied = () => {
    const made = daemon({
      'graph.query': graphResult(root, [graphNode(root, { short_id: 2 }), graphNode('task:uuid-6', { short_id: 6, label: 'Announce it' })], []),
    });
    made.server.task = { ...DETAIL, blocks: [6] };
    return made;
  };

  it('is opened as the task it is, whatever number it has now', async () => {
    const { script } = tied();
    const it = await open(script);
    const row = await inPane().findByRole('button', { name: '#6 Announce it blocks' });
    const get = it.transport.script['task.get'] as (params: Record<string, unknown>) => unknown;
    const moved = taskDetail({ short_id: 8, id: 'uuid-6', title: 'Announce it' });
    it.transport.script['task.get'] = (params: Record<string, unknown>) =>
      params['ref'] === 6 ? taskDetail({ short_id: 6, id: 'uuid-other', title: 'Not that one' }) : ['uuid-6', 8].includes(params['ref'] as string) ? moved : get(params);
    await it.user.click(row);
    await waitFor(() => expect(title()).toHaveTextContent('Announce it'));
  });

  it('that is gone is said to be, and nothing else is opened', async () => {
    const { script } = tied();
    const it = await open(script);
    const row = await inPane().findByRole('button', { name: '#6 Announce it blocks' });
    it.transport.script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 'uuid-6' ? fails('not_found', 'no task uuid-6') : taskDetail({ short_id: 6, id: 'uuid-other' }));
    await it.user.click(row);
    expect(await inPane().findByText('#6 Announce it is gone.')).toBeInTheDocument();
    expect(title()).toHaveTextContent('Ship the pricing page');
  });
});

describe('a task that went while it had an edit and an annotation in progress', () => {
  it('shows both to copy, and takes no more typing', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.type(inPane().getByLabelText('Add an annotation to #2'), 'half a thought');
    await it.user.click(button('Edit'));
    await it.user.type(inPane().getByLabelText('Title'), ' v2');
    it.transport.script['task.get'] = fails('not_found', 'no task 2');
    changed(it, 'undo');
    expect(await inPane().findByText(/^Task #2 was removed elsewhere/)).toBeInTheDocument();
    expect(inPane().getByRole('group', { name: /^Unsent text/ })).toHaveTextContent('half a thought');
    expect(inPane().getByLabelText('Title')).toHaveAttribute('readonly');
    expect(inPane().getByLabelText('Priority')).toBeDisabled();
    await it.user.click(button('Discard draft'));
    expect(inPane().getByRole('group', { name: /^Unsent text/ })).toHaveTextContent('half a thought');
  });
});

describe('the relation a link form was opened on', () => {
  it('stays when the daemon that comes back only takes others', async () => {
    const { script } = daemon({ 'link.add': { id: 'l1', created: true } });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#6');
    await goOffline(it);
    expect(inPane().getByRole('combobox')).toBeDisabled();
    await comeBackWith(it, (method) => method !== 'dependency.add');
    expect(inPane().getByRole('combobox')).toHaveValue('blocked-by');
    const field = inPane().getByRole('textbox', { name: 'Task' });
    expect(field).toHaveValue('#6');
    expect(field).toHaveAttribute('readonly');
    fireEvent.keyDown(field, { key: 'Enter' });
    expect(calls(it, 'link.add')).toEqual([]);

    await it.user.selectOptions(inPane().getByRole('combobox'), 'references');
    expect(inPane().getByRole('textbox', { name: 'Task, document or project' })).not.toHaveAttribute('readonly');
  });
});

describe('taking off a blocker', () => {
  const tied = (label = 'Set the prices') =>
    graphResult(root, [graphNode(root, { short_id: 2 }), graphNode('task:uuid-5', { short_id: 5, label })], []);
  const blocked: TaskDetail = { ...DETAIL, depends_on: [5], unmet_blockers: [{ short_id: 5, title: 'Set the prices' }] };

  function setUp(remove: unknown) {
    const made = daemon({ 'graph.query': () => tied(), 'dependency.remove': remove });
    made.server.task = blocked;
    const blocker = { task: taskDetail({ short_id: 5, title: 'Set the prices' }) };
    const get = made.script['task.get'] as (params: Record<string, unknown>) => unknown;
    made.script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 'uuid-5' ? blocker.task : get(params));
    return { ...made, blocker };
  }
  const press = async (it: Harness) => {
    await it.user.click(await inPane().findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' }));
    await it.user.click(button('Remove dependency'));
  };

  it('that was finished since it was shown removes nothing and asks again', async () => {
    const { script, server } = setUp({ short_id: 2 });
    const it = await open(script);
    await inPane().findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' });
    // Finishing it does not move this task's revision, so the daemon could not refuse.
    server.task = { ...blocked, unmet_blockers: [] };
    await press(it);
    await waitFor(() => expect(inPane().getByRole('alert')).toHaveTextContent('It changed while you were reading.'));
    expect(inPane().getByRole('group')).toHaveTextContent('#2 was blocked by #5 Set the prices.');
    expect(calls(it, 'dependency.remove')).toEqual([]);
  });

  it('is not taken off when the question was closed while both tasks were read again', async () => {
    const { script } = setUp({ short_id: 2 });
    const it = await open(script);
    await inPane().findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' });
    const get = it.transport.script['task.get'] as (params: Record<string, unknown>) => unknown;
    const wire = held();
    it.transport.script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 'uuid-5' ? wire.answer() : get(params));
    await press(it);
    await it.user.click(button('Keep'));
    await wire.release(taskDetail({ short_id: 5, title: 'Set the prices' }));
    expect(calls(it, 'dependency.remove')).toEqual([]);
  });

  it('that was renamed since it was shown removes nothing', async () => {
    const { script, blocker } = setUp({ short_id: 2 });
    const it = await open(script);
    await inPane().findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' });
    blocker.task = taskDetail({ short_id: 5, title: 'Set other prices' });
    await press(it);
    expect(await inPane().findByRole('alert')).toBeInTheDocument();
    expect(calls(it, 'dependency.remove')).toEqual([]);
  });

  it('is looked at again after a refusal, not only the task it is stored on', async () => {
    const { script, server } = setUp(() => {
      server.task = { ...blocked, unmet_blockers: [], _rev: 8 };
      return fails('conflict', 'expected_rev 7 but task is at rev 8');
    });
    const it = await open(script);
    await press(it);
    await waitFor(() => expect(inPane().getByRole('alert')).toHaveTextContent('It changed while you were reading.'));
    expect(calls(it, 'dependency.remove')).toHaveLength(1);
  });

  it('goes ahead on the newer revision when what was shown still holds', async () => {
    let refusals = 0;
    const { script, server } = setUp(() => {
      if (refusals++ > 0) return { short_id: 2 };
      server.task = { ...blocked, tags: ['new'], _rev: 8 };
      return fails('conflict', 'expected_rev 7 but task is at rev 8');
    });
    const it = await open(script);
    await press(it);
    await waitFor(() => expect(calls(it, 'dependency.remove').map((params) => (params as { expected_rev: number }).expected_rev)).toEqual([7, 8]));
  });
});

describe('an answer that comes when the next question is up', () => {
  it('leaves that question standing', async () => {
    const wire = held();
    const { script, server } = daemon({ 'tag.remove': wire.answer });
    server.task = { ...DETAIL, tags: ['alpha', 'beta'] };
    const it = await open(script);
    await it.user.click(button('Remove tag +alpha'));
    await it.user.click(button('Remove tag'));
    await it.user.click(button('Remove tag +beta'));
    server.task = { ...DETAIL, tags: ['beta'], _rev: 8 };
    await wire.release({ short_id: 2 });
    await waitFor(() => expect(inPane().queryByRole('button', { name: 'Remove tag +alpha' })).toBeNull());
    expect(inPane().getByRole('group', { name: 'Remove tag +beta' })).toBeInTheDocument();
    expect(inPane().queryByText('Removed +alpha.')).toBeNull();
  });
});

describe('an Enter that was held down', () => {
  it('confirms nothing it brought into view: only a fresh press does', async () => {
    const { script } = daemon({ 'dependency.add': { short_id: 2 } });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#3');
    const field = inPane().getByRole('textbox', { name: 'Task' });
    fireEvent.keyDown(field, { key: 'Enter' });
    const match = await inPane().findByRole('button', { name: '#3 Task 3' });
    await waitFor(() => expect(match).toHaveFocus());
    // A browser presses the button unless its keydown is prevented.
    expect(fireEvent.keyDown(match, { key: 'Enter', repeat: true })).toBe(false);
    fireEvent.keyDown(field, { key: 'Enter', repeat: true });
    expect(calls(it, 'dependency.add')).toEqual([]);
    expect(fireEvent.keyDown(match, { key: 'Enter' })).toBe(true);
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(calls(it, 'dependency.add')).toHaveLength(1));
  });
});

describe('a question asked again about the same item', () => {
  async function askedTwice() {
    const wire = held();
    const { script, server } = daemon({ 'tag.remove': wire.answer });
    server.task = { ...DETAIL, tags: ['alpha'] };
    const it = await open(script);
    await it.user.click(button('Remove tag +alpha'));
    await it.user.click(button('Remove tag'));
    await it.user.click(button('Keep'));
    await it.user.click(button('Remove tag +alpha'));
    return { wire, server };
  }

  it('is not answered by the reply to the first', async () => {
    const { wire, server } = await askedTwice();
    server.task = { ...DETAIL, tags: ['alpha'], _rev: 9 };
    await wire.release({ short_id: 2 });
    expect(inPane().getByRole('group', { name: 'Remove tag +alpha' })).toBeInTheDocument();
    expect(inPane().queryByText('Removed +alpha.')).toBeNull();
  });

  it('goes with the item, and says that it was removed here', async () => {
    const { wire, server } = await askedTwice();
    server.task = { ...DETAIL, tags: [], _rev: 8 };
    await wire.release({ short_id: 2 });
    expect(inPane().queryByRole('group', { name: 'Remove tag +alpha' })).toBeNull();
    expect(inPane().getByText('Removed +alpha.')).toBeInTheDocument();
  });
});

describe('texts left by a task that is gone', () => {
  it('each name their field, and so do their Copy and Discard', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.type(composer(), 'half a thought');
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#6');
    it.transport.script['task.get'] = fails('not_found', 'no task 2');
    changed(it, 'undo');
    await inPane().findByText('No task #2');
    for (const what of ['an annotation', 'what to link it to']) {
      const name = `${what} for #2 “Ship the pricing page”`;
      const left = within(inPane().getByRole('group', { name: `Unsent text: ${name}` }));
      expect(left.getByRole('button', { name: `Copy ${name}` })).toBeInTheDocument();
      expect(left.getByRole('button', { name: `Discard ${name}` })).toBeInTheDocument();
    }
  });
});

describe('Esc in a form', () => {
  it('gives focus back to the control that opened it, not to its neighbour', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, checks: [{ ...check('c1', 'it loads', 'failed'), evidence: '500 on staging' }] };
    const it = await open(script);
    const mark = button('Mark passed…: it loads');
    await it.user.click(mark);
    await it.user.keyboard('{Escape}');
    expect(mark).toHaveFocus();
    await it.user.click(button('Mark with evidence: it loads'));
    await it.user.keyboard('{Escape}');
    expect(button('Mark with evidence: it loads')).toHaveFocus();
  });
});
