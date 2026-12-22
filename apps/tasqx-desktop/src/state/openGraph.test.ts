import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type { GraphQueryResult } from '../api/types';
import { graphEdge, graphNode, graphResult } from '../test/scripted';
import { createGraphModel, DEFAULT_GRAPH_REQUEST, graphDataOf, layoutGraphModel } from './graph';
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
