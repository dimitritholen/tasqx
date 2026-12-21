import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import { button, changed, check, composer, daemon, DETAIL, goOffline, note, open, pane, title } from '../test/pane';
import type { Harness } from '../test/harness';
import { EDIT_CAPABILITIES, fails, graphEdge, graphNode, graphResult, memoryHit, taskDetail, taskList, taskRow } from '../test/scripted';

/**
 * The two promises of the task pane (D329): a write reaches the item it was
 * meant for and no other, and nothing typed is lost.
 */

const inPane = () => within(pane());
const calls = (it: Harness, method: string) => it.transport.calls.filter((call) => call.method === method).map((call) => call.params);
const tick = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

/** An answer the test lets go of when it wants to. */
function held() {
  const waiting: ((value: unknown) => void)[] = [];
  return {
    answer: () => new Promise((resolve) => waiting.push(resolve)),
    release: async (value: unknown) => {
      await act(async () => waiting.shift()!(value));
      await tick();
    },
  };
}

/** The daemon comes back publishing only what `keep` lets through. */
async function comeBackWith(it: Harness, keep: (method: string) => boolean): Promise<void> {
  const params = Object.fromEntries(Object.entries(EDIT_CAPABILITIES.params).filter(([method]) => keep(method)));
  it.transport.script['core.capabilities'] = {
    ...EDIT_CAPABILITIES,
    methods: [...EDIT_CAPABILITIES.methods, 'graph.query'].filter(keep),
    params: { ...params, 'graph.query': ['root', 'depth', 'relation_types'] },
  };
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
  await tick();
}

describe('a number that becomes another task’s', () => {
  const other = taskDetail({ short_id: 2, id: 'uuid-other', title: 'Renew the certificate', tags: ['launch'], _rev: 7 });

  /** `task.get` as the daemon answers it once #2 was undone and the number given out again. */
  function swap(it: Harness): void {
    it.transport.script['task.get'] = (params: Record<string, unknown>) =>
      params['ref'] === 'uuid-2' ? fails('not_found', 'no task uuid-2') : params['ref'] === 2 || params['ref'] === other.id ? other : taskDetail({ short_id: 1 });
  }

  it('gets neither the write that was on its way nor the text', async () => {
    const wire = held();
    const { script, server } = daemon({ 'tag.remove': wire.answer });
    server.task = { ...DETAIL, tags: ['launch'] };
    const it = await open(script);
    await it.user.type(composer(), 'about the pricing page');
    await it.user.click(button('Remove tag +launch'));
    await it.user.click(button('Remove tag'));
    swap(it);
    changed(it, 'undo');
    await wire.release(fails('not_found', 'no task uuid-2'));
    await waitFor(() => expect(title()).toHaveTextContent('Renew the certificate'));

    // The daemon is told which task by a name no other can get.
    expect(calls(it, 'tag.remove')).toEqual([{ ref: 'uuid-2', tags: ['launch'] }]);
    expect(composer()).toHaveValue('');
    expect(inPane().queryByRole('group', { name: 'Remove tag +launch' })).toBeNull();
    const left = inPane().getByRole('group', { name: 'Unsent text' });
    expect(left).toHaveTextContent('This was an annotation for #2 “Ship the pricing page”, which is gone.');
    expect(left).toHaveTextContent('about the pricing page');
    await it.user.click(within(left).getByRole('button', { name: 'Copy' }));
    expect(await navigator.clipboard.readText()).toBe('about the pricing page');
    await it.user.click(within(left).getByRole('button', { name: 'Discard' }));
    expect(inPane().queryByText('about the pricing page')).toBeNull();
  });

  it('does not open the other’s edit form with this one’s changes', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('Edit'));
    await it.user.type(inPane().getByLabelText('Title'), ' v2');
    swap(it);
    changed(it, 'undo');
    await waitFor(() => expect(title()).toHaveTextContent('Renew the certificate'));
    expect(inPane().queryByLabelText('Title')).toBeNull();
    expect(inPane().getByRole('group', { name: 'Unsent text' })).toHaveTextContent('Title: Ship the pricing page v2');
  });

  it('keeps the text of a task that is gone with nothing in its place', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.type(composer(), 'half a thought');
    it.transport.script['task.get'] = fails('not_found', 'no task 2');
    changed(it, 'undo');
    expect(await inPane().findByText('No task #2')).toBeInTheDocument();
    expect(inPane().getByRole('group', { name: 'Unsent text' })).toHaveTextContent('half a thought');
  });

  it('links the one that was picked, not whoever has its number', async () => {
    const { script } = daemon({ 'dependency.add': { short_id: 2 } });
    const page = script['task.list'] as (params: Record<string, unknown>) => unknown;
    script['task.list'] = (params: Record<string, unknown>) => (params['filter'] === '"old"' ? taskList([taskRow({ short_id: 7, title: 'Old one' })]) : page(params));
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.type(inPane().getByRole('textbox', { name: 'Task' }), 'old');
    await it.user.click(await inPane().findByRole('button', { name: '#7 Old one' }));
    await waitFor(() => expect(calls(it, 'dependency.add')).toEqual([{ ref: 'uuid-2', depends_on: 'uuid-7' }]));
  });
});

describe('removing what the reader saw', () => {
  const noted = (body: string, rev: number): TaskDetail => ({ ...DETAIL, annotations: [note('n1', body)], annotations_total: 1, _rev: rev });
  const checked = (state: 'open' | 'failed', rev: number): TaskDetail => ({ ...DETAIL, checks: [check('c1', 'it loads', state)], _rev: rev });
  const items = [
    ['an annotation', 'annotation.remove', 'Remove annotation', 'Remove annotation: read this', { annotation_id: 'n1' }, noted('read this', 7), noted('written since', 8), 'written since'],
    ['a check', 'check.remove', 'Remove check', 'Remove check: it loads', { check_id: 'c1' }, checked('open', 7), checked('failed', 8), 'Remove this failed check'],
  ] as const;

  it.each(items)('%s changed on the way there stays, and is asked about again', async (_what, method, verb, opener, params, before, after, now) => {
    const { script, server } = daemon({
      [method]: () => {
        server.task = after;
        return fails('conflict', 'expected_rev 7 but task is at rev 8');
      },
    });
    server.task = before;
    const it = await open(script);
    await it.user.click(button(opener));
    await it.user.click(button(verb));
    const ask = await inPane().findByRole('group', { name: new RegExp(`^${verb}:`) });
    await waitFor(() => expect(ask).toHaveTextContent('It changed while you were reading.'));
    expect(ask).toHaveTextContent(now);
    expect(within(ask).queryByRole('button', { name: verb })).toBeNull();
    expect(calls(it, method)).toEqual([{ ref: 'uuid-2', ...params, expected_rev: 7 }]);
  });

  it.each(items)('%s is read again just before, on a daemon that cannot compare', async (_what, method, verb, opener, params, before, after) => {
    const { script, server } = daemon({ [method]: { short_id: 2 } });
    const known = script['core.capabilities'] as typeof EDIT_CAPABILITIES;
    script['core.capabilities'] = { ...known, params: { ...known.params, [method]: ['ref', ...Object.keys(params)] } };
    server.task = before;
    const it = await open(script);
    await it.user.click(button(opener));
    server.task = after;
    await it.user.click(button(verb));
    await waitFor(() => expect(inPane().getByRole('alert')).toHaveTextContent('It changed while you were reading.'));
    expect(calls(it, method)).toEqual([]);
    await it.user.click(button('I have read it'));
    await it.user.click(button(verb));
    await waitFor(() => expect(calls(it, method)).toEqual([{ ref: 'uuid-2', ...params }]));
  });

  it('a dependency stored on a task that was renamed since is not removed', async () => {
    const root = 'task:uuid-2';
    const { script, server } = daemon({
      'graph.query': graphResult(root, [graphNode(root, { short_id: 2 }), graphNode('task:uuid-6', { short_id: 6, label: 'Announce it' })], []),
      'dependency.remove': { short_id: 6 },
    });
    server.task = { ...DETAIL, blocks: [6] };
    const it = await open(script);
    // `task.get` answers #6 as "Task 6": not what the question says.
    await it.user.click(await inPane().findByRole('button', { name: 'Remove dependency: blocks #6 Announce it' }));
    await it.user.click(button('Remove dependency'));
    expect(await inPane().findByRole('alert')).toHaveTextContent('conflict #6 changed since it was read');
    expect(calls(it, 'dependency.remove')).toEqual([]);
  });
});

describe('one submit at a time', () => {
  it('also across closing and opening the pane', async () => {
    const wire = held();
    const { script } = daemon({ 'annotation.add': wire.answer });
    const it = await open(script);
    await it.user.type(composer(), 'said once{Enter}');
    await act(() => it.store.selectTask(1));
    await act(() => it.store.selectTask(2));
    expect(composer()).toHaveValue('said once');
    await it.user.type(composer(), '{Enter}');
    expect(calls(it, 'annotation.add')).toHaveLength(1);
    await wire.release({ short_id: 2 });
    await waitFor(() => expect(composer()).toHaveValue(''));
    expect(calls(it, 'annotation.add')).toHaveLength(1);
  });

  it('a refusal that came while the pane was closed is there when it opens', async () => {
    const wire = held();
    const { script } = daemon({ 'annotation.add': wire.answer });
    const it = await open(script);
    await it.user.type(composer(), 'x{Enter}');
    await act(() => it.store.selectTask(1));
    await wire.release(fails('bad_request', 'annotation body is empty'));
    expect(inPane().queryByRole('alert')).toBeNull();
    await act(() => it.store.selectTask(2));
    expect(inPane().getByRole('alert')).toHaveTextContent('annotation body is empty');
    expect(composer()).toHaveValue('x');
  });
});

describe('a question', () => {
  it('whose item went does not come back when an undo brings the item back', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, tags: ['launch'] };
    const it = await open(script);
    await it.user.click(button('Remove tag +launch'));
    server.task = { ...DETAIL, tags: [], _rev: 8 };
    changed(it, 'tag.remove');
    expect(await inPane().findByText('+launch was already gone; nothing was removed.')).toBeInTheDocument();
    server.task = { ...DETAIL, tags: ['launch'], _rev: 9 };
    it.transport.pushEvent({ op: 'undo', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 9 });
    expect(await inPane().findByRole('button', { name: 'Remove tag +launch' })).toBeInTheDocument();
    expect(inPane().queryByRole('group', { name: 'Remove tag +launch' })).toBeNull();
  });

  it('about the oldest annotation loaded stays when a new one arrives', async () => {
    const all = Array.from({ length: 30 }, (_, at) => note(`n${String(at).padStart(2, '0')}`, `note ${at}`));
    const { script } = daemon({
      'task.get': (params: Record<string, unknown>) => {
        const page = all.slice(-Number(params['annotations_limit']));
        return { ...DETAIL, _rev: all.length, annotations: page, annotations_total: all.length, annotations_next_offset: page.length < all.length ? page.length : null };
      },
    });
    const it = await open(script);
    await it.user.click(button('Remove annotation: note 10'));
    all.push(note('n30', 'a new one'));
    it.transport.pushEvent({ op: 'annotation.add', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 31 });
    expect(await inPane().findByText('a new one')).toBeInTheDocument();
    expect(inPane().getByRole('group', { name: 'Remove annotation: note 10' })).toBeInTheDocument();
    expect(inPane().queryByText(/was already gone/)).toBeNull();
  });

  it('about a blocker is asked again once it no longer blocks', async () => {
    const root = 'task:uuid-2';
    const { script, server } = daemon({
      'graph.query': graphResult(root, [graphNode(root, { short_id: 2 }), graphNode('task:uuid-5', { short_id: 5, label: 'Set the prices' })], []),
    });
    server.task = { ...DETAIL, depends_on: [5], unmet_blockers: [{ short_id: 5, title: 'Set the prices' }] };
    const it = await open(script);
    await it.user.click(await inPane().findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' }));
    server.task = { ...server.task, unmet_blockers: [], _rev: 8 };
    changed(it, 'done');
    await waitFor(() => expect(inPane().getByRole('alert')).toHaveTextContent('It changed while you were reading.'));
    expect(inPane().getByRole('group')).toHaveTextContent('#2 was blocked by #5 Set the prices.');
  });
});

describe('a daemon that takes less than the one before it', () => {
  it('leaves the open forms standing, read-only, with their text', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, checks: [check('c1', 'it loads')], depends_on: [5] };
    const it = await open(script);
    await it.user.type(composer(), 'my finding');
    await it.user.click(button('Add a check'));
    await it.user.keyboard('it is fast');
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#9');
    await goOffline(it);
    await comeBackWith(it, (method) => !/^(annotation|check|dependency|link|tag)\./.test(method));

    for (const [label, text] of [['Add an annotation to #2', 'my finding'], ['New check', 'it is fast'], ['Task', '#9']] as const) {
      expect(inPane().getByRole('textbox', { name: label })).toHaveValue(text);
      expect(inPane().getByRole('textbox', { name: label })).toHaveAttribute('readonly');
    }
    expect(inPane().getAllByText(/does not take this. What you typed is kept/)).toHaveLength(3);
  });

  it('does not let a question it cannot carry out be answered yes', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('More actions for #2'));
    await it.user.click(inPane().getByRole('menuitem', { name: 'Cancel task…' }));
    await goOffline(it);
    await comeBackWith(it, (method) => method !== 'task.cancel');
    expect(button('Cancel task')).toBeDisabled();
    expect(button('Keep it open')).toBeEnabled();
  });
});

describe('what Esc and a vanished target do to typed text', () => {
  it('Esc puts a move away and keeps where to', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, annotations: [note('n1', 'first finding')], annotations_total: 1 };
    const it = await open(script);
    await it.user.click(button('Move annotation: first finding'));
    await it.user.keyboard('#12{Escape}');
    expect(inPane().queryByLabelText('Move to task')).toBeNull();
    expect(button('Move annotation: first finding')).toHaveFocus();
    await it.user.keyboard('{Enter}');
    expect(inPane().getByLabelText('Move to task')).toHaveValue('#12');
  });

  it('evidence for a check that is gone can be copied or let go', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, checks: [check('c1', 'it loads')] };
    const it = await open(script);
    await it.user.click(button('Mark with evidence: it loads'));
    await it.user.keyboard('200 in 40 ms');
    server.task = { ...DETAIL, checks: [], _rev: 8 };
    changed(it, 'check.remove');
    const left = await inPane().findByRole('group', { name: 'Unsent text' });
    expect(left).toHaveTextContent('This was evidence for a check that is gone: “it loads”.');
    expect(left).toHaveTextContent('200 in 40 ms');
    await it.user.click(within(left).getByRole('button', { name: 'Discard' }));
    expect(inPane().queryByText('200 in 40 ms')).toBeNull();
  });
});

describe('an inline form as a whole', () => {
  it('has the focus back in its field after Add is clicked', async () => {
    const { script, server } = daemon({
      'tag.add': () => {
        server.task = { ...DETAIL, tags: ['mobile'], _rev: 8 };
        return { short_id: 2 };
      },
    });
    const it = await open(script);
    await it.user.click(button('Add a tag'));
    await it.user.keyboard('mobile');
    await it.user.click(button('Add'));
    expect(await inPane().findByRole('button', { name: 'Remove tag +mobile' })).toBeInTheDocument();
    await waitFor(() => expect(inPane().getByLabelText('New tag')).toHaveFocus());
  });

  it('answers Esc and letters on its buttons, not only in its field', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('Add a check'));
    await it.user.keyboard('it is fast');
    button('Add').focus();
    await it.user.keyboard('dn');
    expect(calls(it, 'task.done')).toEqual([]);
    expect(screen.queryByRole('form', { name: 'New task' })).toBeNull();
    await it.user.keyboard('{Escape}');
    expect(inPane().queryByLabelText('New check')).toBeNull();
    expect(button('Add a check')).toHaveFocus();
    expect(pane()).toBeInTheDocument();
  });

  it('leaves an input method’s Enter alone, wherever Enter sends', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#9');
    fireEvent.keyDown(inPane().getByRole('textbox', { name: 'Task' }), { key: 'Enter', isComposing: true });
    expect(calls(it, 'dependency.add')).toEqual([]);
  });
});

describe('the search for what to link', () => {
  const many = taskList(Array.from({ length: 6 }, (_, at) => taskRow({ short_id: 10 + at, title: `Price ${at}` })), { total: 23 });

  function searching(tasks: unknown, documents: unknown) {
    const it = daemon({ 'memory.search': documents });
    const page = it.script['task.list'] as (params: Record<string, unknown>) => unknown;
    it.script['task.list'] = (params: Record<string, unknown>) =>
      String(params['filter']).startsWith('"') ? (typeof tasks === 'function' ? (tasks as (params: unknown) => unknown)(params) : tasks) : page(params);
    return it;
  }
  async function search(it: Harness, words: string): Promise<void> {
    await it.user.click(button('Add a blocker or link'));
    await it.user.selectOptions(inPane().getByRole('combobox'), 'references');
    await it.user.type(inPane().getByRole('textbox', { name: 'Task, document or project' }), words);
  }
  const matches = async () => within(await inPane().findByRole('list', { name: 'Matches' })).getAllByRole('button');

  it('says how many more there are', async () => {
    const it = await open(searching(many, { count: 0, total: 0, has_more: false, matched: 'price', hits: [] }).script);
    await search(it, 'price');
    expect(await matches()).toHaveLength(5);
    expect(inPane().getByText(/These are 5 of 23; another word narrows it/)).toBeInTheDocument();
  });

  it('keeps what one source found when the other does not answer', async () => {
    const it = await open(searching(many, fails('internal', 'fts5: database is locked')).script);
    await search(it, 'price');
    expect(await matches()).toHaveLength(5);
    expect(inPane().getByText(/^Documents could not be searched./)).toBeInTheDocument();
  });

  it('does not show an old answer when earlier words are typed again', async () => {
    let round = 0;
    const answer = () => taskList([taskRow({ short_id: 20 + round, title: `Round ${round++}` })]);
    const it = await open(searching(answer, { count: 0, total: 0, has_more: false, matched: '', hits: [] }).script);
    await search(it, 'price');
    expect((await matches())[0]).toHaveTextContent('#20 Round 0');
    await it.user.keyboard('s{Backspace}');
    expect(inPane().queryByText('Round 0', { exact: false })).toBeNull();
    await waitFor(() => expect(inPane().getByRole('list', { name: 'Matches' })).not.toHaveTextContent('Round 0'));
  });

  it('tells two documents with one title apart', async () => {
    const hits = ['aaaaaaaa-1', 'aaaaaaaa-2'].map((id) => memoryHit({ id, kind: 'doc', title: 'Pricing' }));
    const it = await open(searching(taskList([]), { count: 2, total: 2, has_more: false, matched: 'pricing', hits }).script);
    await search(it, 'pricing');
    const names = (await matches()).map((each) => each.getAttribute('aria-label'));
    expect(new Set(names).size).toBe(2);
  });
});

describe('names that would be the same', () => {
  it('are told apart by when it was written, or by its id', async () => {
    const root = 'task:uuid-2';
    const { script, server } = daemon({
      'graph.query': graphResult(
        root,
        [graphNode(root, { short_id: 2 }), graphNode('memory:m1', { label: 'Ruling' }), graphNode('memory:m2', { label: 'Ruling' })],
        [graphEdge(root, 'memory:m1', { id: 'link:l1', relation: 'references', source: 'links' }), graphEdge(root, 'memory:m2', { id: 'link:l2', relation: 'references', source: 'links' })],
      ),
    });
    const same = 'a long opening that two annotations have in common, ';
    server.task = {
      ...DETAIL,
      annotations: [{ ...note('n1', `${same}one`), created: '2026-09-01T09:00:00.000Z' }, { ...note('n2', `${same}two`), created: '2026-09-02T09:00:00.000Z' }],
      annotations_total: 2,
    };
    await open(script);
    await inPane().findAllByText('Ruling');
    const names = inPane().getAllByRole('button').map((each) => each.getAttribute('aria-label') ?? each.textContent!);
    expect(names.filter((name) => names.indexOf(name) !== names.lastIndexOf(name))).toEqual([]);
  });
});
