import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type { GraphEdgeRow, LinkAddResult, MemoryDoc, TaskDetail } from '../api/types';
import { promoteInGraphData } from './graph';
import { splitNodeId } from './nodeId';
import type { GraphHost } from './openGraph';

/** The `_rev` of a task or memory node, or null for a kind that carries none. */
async function nodeRev(client: ApiClient, nodeId: string): Promise<number | null> {
  const [type, id] = splitNodeId(nodeId);
  if (type === 'task') return (await client.request<TaskDetail>('task.get', { ref: id, annotations_limit: 1 }))._rev;
  if (type === 'memory') return (await client.request<MemoryDoc>('memory.get', { id }))._rev;
  return null;
}

/**
 * Promote an inferred edge to an explicit link (D160): `link.add` with the
 * `from` endpoint's last-read `_rev` as `expected_rev` where that endpoint
 * has one (a task or a memory doc), read immediately before so a stale page
 * cannot write over a concurrent change. The inferred edge is replaced by
 * the structural one the server now stores, and stays selected if it was: only
 * in the graph it was promoted in, as another may be open once this answers.
 * Throws the API's error as-is.
 */
export async function promoteEdge(host: GraphHost, client: ApiClient, edgeId: string, relation: string): Promise<LinkAddResult> {
  const { graph: seen, graphRequest } = host.read();
  const edge = seen.data?.edges.find((candidate) => candidate.id === edgeId);
  if (edge === undefined || edge.kind !== 'inferred') {
    throw new ApiError('bad_request', `desktop client: ${edgeId} is not an inferred edge on screen`);
  }
  // An undo that is out can change that revision, so it is read in turn too.
  const link = await host.steps().hold(async () => {
    const rev = await nodeRev(client, edge.from);
    return client.request<LinkAddResult>('link.add', {
      from: edge.from,
      to: edge.to,
      relation,
      ...(rev !== null && client.supportsParam('link.add', 'expected_rev') ? { expected_rev: rev } : {}),
    });
  });
  const structural: GraphEdgeRow = {
    id: `link:${link.id}`,
    from: link.from,
    to: link.to,
    relation: link.relation,
    kind: 'structural',
    confidence: null,
    source: 'links',
  };
  const { graph, graphSelection, graphRequest: open } = host.read();
  if (graph.data !== null && open === graphRequest) {
    const isSelected = graphSelection?.kind === 'edge' && graphSelection.id === edgeId;
    host.set({
      graph: { ...graph, data: promoteInGraphData(graph.data, edgeId, structural) },
      ...(isSelected ? { graphSelection: { kind: 'edge', id: structural.id } } : {}),
    });
  }
  return link;
}
