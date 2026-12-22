import type { GraphEdgeRow, GraphNodeRow } from '../api/types';
import { freeSpots } from './graphPlaces';
import { formatConfidence, type EdgeAttrs, type GraphData, type GraphModel, type GraphPins, type NodeAttrs } from './graph';

/** The Graphology instance the renderer draws, brought in line with what was read. */

type Place = { x: number; y: number };

/** A stable pseudo-random point per id, so a fresh layout starts the same way every time. */
function seedPosition(id: string): Place {
  let hash = 2166136261;
  for (let i = 0; i < id.length; i += 1) {
    hash ^= id.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  const angle = ((hash >>> 0) % 3600) / 3600 * Math.PI * 2;
  const radius = 10 + ((hash >>> 12) % 100);
  return { x: Math.cos(angle) * radius, y: Math.sin(angle) * radius };
}

type Facts = Omit<NodeAttrs, 'x' | 'y' | 'fixed' | 'hidden'>;

const factsOf = (node: GraphNodeRow, root: string | null): Facts => ({
  label: node.label,
  size: node.id === root ? 10 : node.type === 'project' ? 8 : 5,
  nodeType: node.type,
  project: node.project,
  status: node.status,
  modified: node.modified,
});

function edgeFacts(edge: GraphEdgeRow): Omit<EdgeAttrs, 'hidden'> {
  const inferred = edge.kind === 'inferred';
  return {
    relation: edge.relation,
    kind: edge.kind,
    confidence: edge.confidence,
    source: edge.source,
    type: inferred ? 'dashed' : 'line',
    size: inferred ? 1 : 2,
    label: inferred ? `${edge.relation} · ${formatConfidence(edge.confidence)}` : null,
  };
}

/** Whether `attrs` says something else than `facts`: the renderer redraws for every write. */
const differs = <T extends object>(attrs: T, facts: Partial<T>): boolean => (Object.keys(facts) as (keyof T)[]).some((key) => attrs[key] !== facts[key]);

function dropGone(graph: GraphModel, data: GraphData): void {
  const wanted = new Set(data.nodes.map((node) => node.id));
  graph.forEachNode((id) => {
    if (!wanted.has(id)) graph.dropNode(id);
  });
  const edgeIds = new Set(data.edges.map((edge) => edge.id));
  graph.forEachEdge((id) => {
    if (!edgeIds.has(id)) graph.dropEdge(id);
  });
}

/** Where each new node starts: beside a neighbour already placed, so an expansion grows out of the node it came from. */
function besideNeighbours(graph: GraphModel, data: GraphData): (id: string) => Place {
  const anchors = new Map<string, string>();
  for (const edge of data.edges) {
    anchors.set(edge.to, edge.from);
    if (!anchors.has(edge.from)) anchors.set(edge.from, edge.to);
  }
  return (id) => {
    const anchor = anchors.get(id);
    const seed = seedPosition(id);
    if (anchor === undefined || !graph.hasNode(anchor)) return seed;
    const near = graph.getNodeAttributes(anchor);
    return { x: near.x + seed.x / 20, y: near.y + seed.y / 20 };
  };
}

function putNodes(graph: GraphModel, data: GraphData, placeOf: (id: string) => Place): boolean {
  let added = false;
  for (const node of data.nodes) {
    const facts = factsOf(node, data.root);
    if (!graph.hasNode(node.id)) {
      graph.addNode(node.id, { ...facts, ...placeOf(node.id), fixed: false, hidden: false });
      added = true;
    } else if (differs<NodeAttrs>(graph.getNodeAttributes(node.id), facts)) graph.mergeNodeAttributes(node.id, facts);
  }
  return added;
}

function putEdges(graph: GraphModel, data: GraphData): void {
  for (const edge of data.edges) {
    if (edge.from === edge.to || !graph.hasNode(edge.from) || !graph.hasNode(edge.to)) continue;
    const facts = edgeFacts(edge);
    if (!graph.hasEdge(edge.id)) graph.addDirectedEdgeWithKey(edge.id, edge.from, edge.to, { ...facts, hidden: false });
    else if (differs<EdgeAttrs>(graph.getEdgeAttributes(edge.id), facts)) graph.mergeEdgeAttributes(edge.id, facts);
  }
}

/**
 * Bring the Graphology instance in line with `data`, in place so a renderer
 * attached to it keeps its camera: nodes and edges that left are dropped, new
 * ones are added, the rest say what they say now, and pins are applied.
 * Returns whether a layout pass is worth running: a node was added, and this
 * is not the drawn neighbourhood read again, whose nodes keep their places
 * and whose new ones go where there is room (D350).
 */
export function syncGraphModel(graph: GraphModel, data: GraphData, pins: GraphPins): boolean {
  dropGone(graph, data);
  const inPlace = data.inPlace === true && graph.order > 0;
  const added = putNodes(graph, data, inPlace ? freeSpots(graph, data.edges) : besideNeighbours(graph, data));
  putEdges(graph, data);
  graph.updateEachNodeAttributes((id, attrs) => {
    const pin = pins[id];
    if (pin === undefined) return attrs.fixed ? { ...attrs, fixed: false } : attrs;
    return pin === null ? { ...attrs, fixed: true } : { ...attrs, ...pin, fixed: true };
  });
  return added && !inPlace;
}
