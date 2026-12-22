import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type { GraphQueryResult } from '../api/types';
import { graphEdge, graphNode, graphResult } from '../test/scripted';
import { createGraphModel, DEFAULT_GRAPH_FILTERS, DEFAULT_GRAPH_REQUEST, graphDataOf, layoutGraphModel } from './graph';
import type { GraphModel, GraphRequest } from './graph';
import { syncGraphModel } from './graphSync';
import { initialState } from './initialState';
import { OpenGraph } from './openGraph';

const ROOT = 'task:a';
const request: GraphRequest = { ...DEFAULT_GRAPH_REQUEST, root: ROOT };
const around = (...ids: string[]) => graphResult(ROOT, [ROOT, ...ids].map((id) => graphNode(id)), ids.map((id) => graphEdge(ROOT, id)));

/** An open graph whose reads the test answers one at a time. */
function opened() {
  let state = initialState();
  const asks: { root: unknown; answer: (result: GraphQueryResult | ApiError) => Promise<void> }[] = [];
  const client = {
    request: (_method: string, params: Record<string, unknown>) =>
      new Promise((resolve, reject) =>
        asks.push({
          root: params['root'],
          answer: async (result) => {
            if (result instanceof ApiError) reject(result);
            else resolve(result);
            await new Promise((settled) => setTimeout(settled, 0));
          },
        }),
      ),
  } as unknown as ApiClient;
  const graph = new OpenGraph({ read: () => state, client: () => client, set: (patch) => void (state = { ...state, ...patch }) });
  const ids = () => state.graph.data?.nodes.map((node) => node.id).slice(1);
  return { graph, asks, ids, state: () => state };
}

async function drawn() {
  const it = opened();
  it.graph.open(request, true);
  await it.asks[0]!.answer(around('task:b'));
  return it;
}

describe('the open graph after an event', () => {
  it('has one read in flight and one after it, however many events come', async () => {
    const { graph, asks, ids } = await drawn();
    for (let at = 0; at < 20; at += 1) void graph.refresh();
    expect(asks).toHaveLength(2);
    await asks[1]!.answer(around('task:c'));
    expect(asks).toHaveLength(3);
    await asks[2]!.answer(around('task:d'));
    expect(asks).toHaveLength(3);
    expect(ids()).toEqual(['task:d']);
  });

  it('reads again after a load that an event overtook', async () => {
    const { graph, asks, ids } = opened();
    graph.open(request, true);
    void graph.refresh();
    expect(asks).toHaveLength(1);
    await asks[0]!.answer(around('task:b'));
    await asks[1]!.answer(around('task:c'));
    expect(ids()).toEqual(['task:c']);
  });

  it('waits while the canvas moves, and shows it when that has come to rest', async () => {
    const { graph, asks, ids, state } = await drawn();
    graph.move(true);
    void graph.refresh();
    await asks[1]!.answer(around('task:c'));
    expect(ids()).toEqual(['task:b']);
    expect(state().graphNews).toMatchObject({ error: null });
    graph.move(false);
    expect(ids()).toEqual(['task:c']);
    expect(state().graphNews).toBeNull();
  });

  it('coming to rest with a node selected still waits', async () => {
    const { graph, asks, ids, state } = await drawn();
    graph.move(true);
    graph.select({ kind: 'node', id: 'task:b' });
    void graph.refresh();
    await asks[1]!.answer(around('task:c'));
    graph.move(false);
    expect(ids()).toEqual(['task:b']);
    expect(state().graphNews).not.toBeNull();
  });

  it('drops an answer to the neighbourhood that was left', async () => {
    const { graph, asks, ids } = await drawn();
    void graph.refresh();
    graph.open({ ...request, depth: 3 }, false);
    await asks[1]!.answer(around('task:old'));
    await asks[2]!.answer(around('task:new'));
    expect(ids()).toEqual(['task:new']);
    expect(asks).toHaveLength(3);
  });

  it('an expansion that fails leaves the drawing, and is in what is tried again', async () => {
    const { graph, asks, ids, state } = await drawn();
    void graph.expand('task:b');
    await asks[1]!.answer(new ApiError('internal', 'disk full'));
    expect(state().graph).toMatchObject({ loading: false, error: null });
    expect(state().graphNews?.error?.code).toBe('internal');
    graph.show();
    await asks[2]!.answer(around('task:b'));
    expect(asks[3]!.root).toBe('task:b');
    await asks[3]!.answer(graphResult('task:b', [graphNode('task:b'), graphNode('task:z')], [graphEdge('task:b', 'task:z')]));
    expect(ids()).toEqual(['task:b', 'task:z']);
    expect(state().graphNews).toBeNull();
  });

  const hopTo = (id: string) => graphResult('task:b', [graphNode('task:b'), graphNode(id)], [graphEdge('task:b', id)]);

  it('an expansion that a later read of the whole overtook brings nothing back', async () => {
    const { graph, asks, ids, state } = await drawn();
    graph.select({ kind: 'node', id: 'task:b' });
    void graph.expand('task:b');
    void graph.refresh();
    // The link to `task:c` went meanwhile: the later read, its hop included, is without it.
    await asks[2]!.answer(around('task:b'));
    await asks[3]!.answer(graphResult('task:b', [graphNode('task:b')], []));
    await asks[1]!.answer(hopTo('task:c'));
    expect(ids()).toEqual(['task:b']);
    expect(state().graph.loading).toBe(false);
    expect(asks).toHaveLength(4);
  });

  it('two expansions out at once both land, whichever answers first', async () => {
    const { graph, asks, ids } = await drawn();
    void graph.expand('task:b');
    void graph.expand(ROOT);
    await asks[2]!.answer(around('task:d'));
    await asks[1]!.answer(hopTo('task:c'));
    expect(ids()).toEqual(['task:b', 'task:d', 'task:c']);
  });

  it('gives no notice of a change that the filters hide, and one that is waiting goes with them', async () => {
    const { graph, asks, ids, state } = await drawn();
    graph.select({ kind: 'node', id: ROOT });
    graph.filterBy({ ...DEFAULT_GRAPH_FILTERS, nodeTypes: ['task'] });
    void graph.refresh();
    await asks[1]!.answer(around('task:b', 'annotation:n'));
    expect(state().graphNews).toBeNull();
    expect(ids()).toEqual(['task:b', 'annotation:n']);
    graph.filterBy(DEFAULT_GRAPH_FILTERS);
    void graph.refresh();
    await asks[2]!.answer(around('task:b', 'annotation:n', 'annotation:m'));
    expect(state().graphNews).not.toBeNull();
    graph.filterBy({ ...DEFAULT_GRAPH_FILTERS, nodeTypes: ['task'] });
    expect(state().graphNews).toBeNull();
  });

  it('a pinned node is in the picture whatever the filters say', async () => {
    const { graph, asks, state } = await drawn();
    graph.select({ kind: 'node', id: ROOT });
    graph.togglePin('task:b');
    graph.filterBy({ ...DEFAULT_GRAPH_FILTERS, nodeTypes: ['memory'] });
    void graph.refresh();
    await asks[1]!.answer(graphResult(ROOT, [graphNode(ROOT), graphNode('task:b', { label: 'Renamed' })], []));
    expect(state().graphNews).not.toBeNull();
  });

  it('a root that was not there is drawn once it is, and the error stays until then', async () => {
    const { graph, asks, ids, state } = opened();
    graph.open(request, true);
    await asks[0]!.answer(new ApiError('not_found', 'no task'));
    void graph.refresh();
    expect(state().graph.error?.code).toBe('not_found');
    await asks[1]!.answer(new ApiError('not_found', 'no task'));
    expect(state().graph.error?.code).toBe('not_found');
    expect(state().graphNews).toBeNull();
    void graph.refresh();
    await asks[2]!.answer(around('task:b'));
    expect(state().graph.error).toBeNull();
    expect(ids()).toEqual(['task:b']);
  });

  it('what the reader asked for is not held back by a read that was out already', async () => {
    const { graph, asks, ids } = await drawn();
    graph.select({ kind: 'node', id: 'task:b' });
    void graph.refresh();
    void graph.refresh(true);
    await asks[1]!.answer(around('task:b', 'task:c'));
    await asks[2]!.answer(around('task:b', 'task:d'));
    expect(ids()).toEqual(['task:b', 'task:d']);
  });
});

describe('what is drawn in place', () => {
  const places = (graph: GraphModel) => new Map(graph.mapNodes((id, { x, y }) => [id, { x, y }]));
  const inPlace = (...ids: string[]) => ({ ...graphDataOf(around(...ids)), inPlace: true as const });
  const laidOut = () => {
    const graph = createGraphModel();
    expect(syncGraphModel(graph, graphDataOf(around('task:b', 'task:c', 'task:d')), {})).toBe(true);
    layoutGraphModel(graph);
    return graph;
  };

  it('keeps every node where it is, and puts a new one beside its neighbour where there is room', () => {
    const graph = laidOut();
    const before = places(graph);
    expect(syncGraphModel(graph, inPlace('task:b', 'task:d', 'task:e', 'task:f'), {})).toBe(false);
    const after = places(graph);
    for (const id of [ROOT, 'task:b', 'task:d']) expect(after.get(id)).toEqual(before.get(id));
    expect(after.has('task:c')).toBe(false);
    const spots = [...after.values()].map(({ x, y }) => `${x.toFixed(3)},${y.toFixed(3)}`);
    expect(new Set(spots).size).toBe(5);
    // Inside the square that was in sight, as the renderer keeps its frame.
    const side = (of: Map<string, { x: number; y: number }>, axis: 'x' | 'y') => Math.max(...[...of.values()].map((at) => at[axis])) - Math.min(...[...of.values()].map((at) => at[axis]));
    const wide = Math.max(side(before, 'x'), side(before, 'y'));
    expect(Math.max(side(after, 'x'), side(after, 'y'))).toBeLessThanOrEqual(wide * 1.001);
  });

  it('is laid out when nothing of what was drawn is left', () => {
    const graph = laidOut();
    const other = { ...graphDataOf(graphResult('task:x', [graphNode('task:x'), graphNode('task:y')], [])), inPlace: true as const };
    expect(syncGraphModel(graph, other, {})).toBe(true);
  });

  it('writes to no node or edge that says the same as before', () => {
    const graph = laidOut();
    syncGraphModel(graph, inPlace('task:b', 'task:c', 'task:d'), {});
    const written = vi.fn();
    for (const event of ['nodeAdded', 'nodeDropped', 'nodeAttributesUpdated', 'edgeAdded', 'edgeDropped', 'edgeAttributesUpdated'] as const) graph.on(event, written);
    syncGraphModel(graph, inPlace('task:b', 'task:c', 'task:d'), {});
    expect(written).not.toHaveBeenCalled();
  });
});
