import { waitFor, within } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { button, daemon, DETAIL, note, open, pane } from '../test/pane';
import { fails, graphEdge, graphNode, graphResult, memoryHit, taskList, taskRow } from '../test/scripted';

/** Finding what to link, and telling apart what reads the same (D329). */

const inPane = () => within(pane());

describe('the search for what to link', () => {
  const many = taskList(Array.from({ length: 6 }, (_, at) => taskRow({ short_id: 10 + at, title: `Price ${at}` })), { total: 23 });

  function searching(tasks: unknown, documents: unknown) {
    const it = daemon({ 'memory.search': documents });
    const page = it.script['task.list'] as (params: Record<string, unknown>) => unknown;
    it.script['task.list'] = (params: Record<string, unknown>) =>
      String(params['filter']).startsWith('title:') ? (typeof tasks === 'function' ? (tasks as (params: unknown) => unknown)(params) : tasks) : page(params);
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
  it('are told apart by the id when both were written at one time', async () => {
    const { script, server } = daemon();
    const same = (id: string) => ({ ...note(id, `a long opening that two annotations have in common, ${id}`), created: '2026-09-01T09:00:00.000Z' });
    server.task = { ...DETAIL, annotations: [same('note-0000aaaa'), same('note-0000bbbb')], annotations_total: 2 };
    await open(script);
    const names = () => inPane().getAllByRole('button', { name: /^Edit annotation/ }).map((each) => each.getAttribute('aria-label')!);
    expect(names()[0]).toMatch(/, 0000bbbb$/);
    expect(names()[1]).toMatch(/, 0000aaaa$/);
  });

  it('are told apart by when each was written, and two documents by their id', async () => {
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
