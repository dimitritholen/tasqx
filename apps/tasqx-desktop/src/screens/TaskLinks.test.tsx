import { screen, waitFor, within } from '@testing-library/react';

import type { GraphEdgeRow } from '../api/types';
import { button, daemon, DETAIL, goOffline, open, pane } from '../test/pane';
import { fails, graphNode, graphResult, memoryHit, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

const ROOT = `task:${DETAIL.id}`;
const edge = (id: string, from: string, to: string, relation: string, source = 'links'): GraphEdgeRow => ({
  id,
  from,
  to,
  relation,
  kind: 'structural',
  confidence: null,
  source,
});
const NODES = [
  graphNode(ROOT, { short_id: 2, label: DETAIL.title }),
  graphNode('task:uuid-5', { short_id: 5, label: 'Set the prices' }),
  graphNode('task:uuid-6', { short_id: 6, label: 'Announce it' }),
  graphNode('memory:d1', { label: 'Pricing ruling' }),
];
const GRAPH = graphResult(ROOT, NODES, [edge('link:l1', ROOT, 'memory:d1', 'implements_decision'), edge('link:l2', 'memory:d1', ROOT, 'references')]);
const TIED = { ...DETAIL, depends_on: [5], unmet_blockers: [{ short_id: 5, title: 'Set the prices' }], blocks: [6] } as typeof DETAIL;

function tied(overrides: Script = {}) {
  const it = daemon({ 'graph.query': () => graph.now, ...overrides });
  const graph = { now: GRAPH };
  it.server.task = TIED;
  const read = it.script['task.get'] as (params: Record<string, unknown>) => unknown;
  const others: Record<string, unknown> = {
    'uuid-5': taskDetail({ short_id: 5, title: 'Set the prices' }),
    // The task that waits for this one.
    'uuid-6': taskDetail({ short_id: 6, title: 'Announce it', depends_on: [2], _rev: 3 }),
  };
  it.script['task.get'] = (params: Record<string, unknown>) => others[String(params['ref'])] ?? read(params);
  return { ...it, graph };
}

const linked = () => within(pane()).getByRole('region', { name: 'Linked' });

describe('what a task is tied to (#114)', () => {
  it('removes a dependency from the task it is stored on, whichever end is open', async () => {
    const { script, server } = tied({
      'dependency.remove': (params: Record<string, unknown>) => {
        server.task = params['ref'] === 'uuid-2' ? { ...server.task, depends_on: [], unmet_blockers: [] } : { ...server.task, blocks: [] };
        return { short_id: params['ref'] };
      },
    });
    const it = await open(script);
    await it.user.click(await within(linked()).findByRole('button', { name: 'Remove dependency: blocked by #5 Set the prices' }));
    expect(within(linked()).getByRole('group')).toHaveTextContent('Remove this dependency? #2 blocked by #5 Set the prices. Both tasks stay.');
    await it.user.click(button('Remove dependency'));
    expect(await within(linked()).findByText('Removed the dependency.')).toBeInTheDocument();

    await it.user.click(button('Remove dependency: blocks #6 Announce it'));
    await it.user.click(button('Remove dependency'));
    await waitFor(() => expect(within(linked()).queryByText(/Announce it/)).toBeNull());
    expect(it.transport.calls.filter((call) => call.method === 'dependency.remove').map((call) => call.params)).toEqual([
      { ref: 'uuid-2', depends_on: 'uuid-5', expected_rev: 7 },
      { ref: 'uuid-6', depends_on: 'uuid-2', expected_rev: 3 },
    ]);
  });

  it('removes one link by its own id; the other to the same document stays', async () => {
    const { script, graph } = tied({
      'link.remove': () => {
        graph.now = { ...GRAPH, edges: GRAPH.edges.slice(1) };
        return { id: 'l1', removed: true };
      },
    });
    const it = await open(script);
    await it.user.click(await within(linked()).findByRole('button', { name: 'Remove link: implements Pricing ruling' }));
    expect(within(linked()).getByRole('group')).toHaveTextContent('undo does not bring the link back');
    await it.user.click(button('Remove link'));
    await waitFor(() => expect(within(linked()).queryByRole('button', { name: /^Pricing ruling implements/ })).toBeNull());
    expect(within(linked()).getByRole('button', { name: 'Pricing ruling referenced by' })).toBeInTheDocument();
    expect(it.transport.calls.find((call) => call.method === 'link.remove')?.params).toEqual({ id: 'l1' });
  });

  it('a link removed elsewhere takes its question with it', async () => {
    const { script, graph } = tied();
    const it = await open(script);
    await it.user.click(await within(linked()).findByRole('button', { name: 'Remove link: implements Pricing ruling' }));
    graph.now = { ...GRAPH, edges: GRAPH.edges.slice(1) };
    it.transport.pushEvent({ op: 'link.remove', entity: 'link', entity_id: 'l1' });
    expect(await within(linked()).findByText('That link was already gone; nothing was removed.')).toBeInTheDocument();
    expect(within(linked()).queryByRole('group')).toBeNull();
    expect(it.transport.countOf('link.remove')).toBe(0);
  });

  it('adds a dependency the other way round, by id', async () => {
    const { script } = tied({ 'dependency.add': { short_id: 9 } });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.selectOptions(within(linked()).getByRole('combobox'), 'blocks');
    await it.user.type(within(linked()).getByRole('textbox', { name: 'Task' }), '#9');
    expect(await within(linked()).findByRole('button', { name: '#9 Task 9' })).toBeInTheDocument();
    await it.user.keyboard('{Enter}');
    await waitFor(() =>
      expect(it.transport.calls.find((call) => call.method === 'dependency.add')?.params).toEqual({ ref: 'uuid-9', depends_on: 'uuid-2' }),
    );
  });

  it('finds the other end by words, and links the one picked', async () => {
    const { script } = tied({
      'memory.search': { count: 1, total: 1, has_more: false, matched: 'pricing', hits: [memoryHit({ id: 'd1', kind: 'doc', title: 'Pricing ruling' })] },
      'link.add': { id: 'l1', from: 'memory:d1', to: ROOT, relation: 'contradicts', metadata: null, created_at: DETAIL.created, created: false },
    });
    const page = script['task.list'];
    script['task.list'] = (params: Record<string, unknown>) =>
      params['filter'] === '"pricing"'
        ? taskList([taskRow({ short_id: 2, title: 'Ship the pricing page' }), taskRow({ short_id: 7, title: 'Old pricing' })], { total: 2 })
        : typeof page === 'function'
          ? (page as (params: Record<string, unknown>) => unknown)(params)
          : page;
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.selectOptions(within(linked()).getByRole('combobox'), 'contradicted by');
    await it.user.type(within(linked()).getByRole('textbox', { name: 'Task, document or project' }), 'pricing');
    const matches = await within(linked()).findByRole('list', { name: 'Matches' });
    // The task itself matches too, and cannot be linked to itself.
    expect(within(matches).getAllByRole('button').map((each) => each.textContent?.trim())).toEqual(['#7 Old pricing', 'Pricing ruling']);
    expect(within(linked()).getByText(/Documents are found by whole words/)).toBeInTheDocument();
    await it.user.keyboard('{Enter}');
    expect(within(matches).getByRole('button', { name: '#7 Old pricing' })).toHaveFocus();
    expect(it.transport.countOf('link.add')).toBe(0);
    // Not the pane's Done.
    await it.user.keyboard('d');
    expect(it.transport.countOf('task.done')).toBe(0);
    await it.user.keyboard('{Tab}{Enter}');
    expect(await within(linked()).findByText('That link was there already.')).toBeInTheDocument();
    expect(it.transport.calls.find((call) => call.method === 'link.add')?.params).toEqual({ from: 'memory:d1', to: ROOT, relation: 'contradicts' });
    expect(within(linked()).getByRole('textbox')).toHaveFocus();
  });

  it('a refused link keeps the relation and the target, also over another task', async () => {
    const { script } = tied({ 'link.add': fails('conflict', 'they are tied already') });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.selectOptions(within(linked()).getByRole('combobox'), 'supersedes');
    await it.user.type(within(linked()).getByRole('textbox'), '99');
    await it.user.click(await within(linked()).findByRole('button', { name: 'Add' }));
    expect(await within(linked()).findByText('they are tied already')).toBeInTheDocument();
    await it.store.selectTask(1);
    await it.store.selectTask(2);
    await waitFor(() => expect(within(linked()).getByRole('textbox')).toHaveValue('99'));
    expect(within(linked()).getByRole('combobox')).toHaveDisplayValue('supersedes');
  });

  it('offline neither removes nor adds', async () => {
    const it = await open(tied().script);
    await within(linked()).findByRole('button', { name: 'Remove link: implements Pricing ruling' });
    await goOffline(it);
    expect(button('Remove link: implements Pricing ruling')).toBeDisabled();
    expect(button('Add a blocker or link')).toBeDisabled();
    expect(screen.queryByRole('form', { name: 'Link #2' })).toBeNull();
  });
});
