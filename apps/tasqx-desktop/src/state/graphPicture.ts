import { keepsEdge, keepsNode, type GraphData, type GraphFilters, type GraphPins } from './graph';

/** What the reader sees of a neighbourhood: what the filters on screen leave, and every pinned node. */
export interface Look {
  filters: GraphFilters;
  pins: GraphPins;
}

function seen({ root, truncated, omittedNodes, omittedEdges, nodes, edges }: GraphData, { filters, pins }: Look): string {
  const shown = nodes.filter((node) => keepsNode({ ...node, nodeType: node.type, fixed: node.id in pins }, filters));
  const ids = new Set(shown.map((node) => node.id));
  const drawn = edges.filter((edge) => ids.has(edge.from) && ids.has(edge.to) && keepsEdge(edge, filters));
  return JSON.stringify([
    [root, truncated, omittedNodes, omittedEdges],
    shown.map(({ id, label, summary, project, status }) => JSON.stringify([id, label, summary, project, status])).sort(),
    drawn.map(({ id, relation, kind, confidence, source }) => JSON.stringify([id, relation, kind, confidence, source])).sort(),
  ]);
}

/**
 * Whether two readings draw the same picture, whatever their order. When a
 * node was last modified is not in it: that moves with writes nobody sees here.
 */
export const samePicture = (a: GraphData, b: GraphData, look: Look): boolean => seen(a, look) === seen(b, look);
