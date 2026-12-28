import type { ApiClient } from '../api/client';
import type { GraphNodeRow, GraphQueryResult } from '../api/types';

/** The task that an annotation is on now, by the annotation's own id: the number a search or a screen has for it may be another task's (D329). */
export async function annotationOwner(client: ApiClient, annotation: string): Promise<GraphNodeRow | undefined> {
  const query = { root: `annotation:${annotation}`, depth: 1, relation_types: ['has_annotation'] };
  const { nodes } = await client.request<GraphQueryResult>('graph.query', query);
  return nodes.find(({ type }) => type === 'task');
}
