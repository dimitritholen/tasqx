import Graph from 'graphology';
import forceAtlas2 from 'graphology-layout-forceatlas2';

import type { GraphEdgeRow, GraphNodeRow, GraphNodeType, GraphQueryResult } from '../api/types';

/**
 * The Graph screen's model: what `graph.query` answered, merged across
 * expansions, and the one Graphology instance the renderer draws (D160). Every
 * step here is pure or touches only the Graphology object it is handed, so the
 * build, filter and layout steps are the same code in the screen, the unit
 * tests and the 1,000-node performance test — only the WebGL draw is not.
 */

/** `graph.query`'s own bounds: depth 0–4 (default 2), nodes 1–1000 (the API defaults to 250; the screen asks for 100, as 250 is a hairball). */
export const GRAPH_DEFAULT_DEPTH = 2;
export const GRAPH_MAX_DEPTH = 4;
export const GRAPH_DEFAULT_NODES = 100;
export const GRAPH_MAX_NODES = 1000;
export const GRAPH_NODE_LIMITS = [100, 250, 500, 1000] as const;

/**
 * Edges asked for per node: 3 × 100 is the screen default, and 3 ×
 * 1000 stays inside its 5,000 ceiling.
 */
export function maxEdgesFor(maxNodes: number): number {
  return Math.min(5000, maxNodes * 3);
}

/** `graph.query`'s whole-store sets: open tasks with unmet blockers, and nodes no edge touches. */
export type GraphSelect = 'blocked' | 'orphans';

/** What the screen asks the server for. `tag` is the one filter only the server can apply. */
export interface GraphRequest {
  /** The node the walk starts from; null when `select` names a whole-store set instead. */
  root: string | number | null;
  /** A whole-store set (D160's `select`): the walk has no root and no depth. */
  select: GraphSelect | null;
  depth: number;
  maxNodes: number;
  includeInferred: boolean;
  tag: string | null;
  /** Relation types the walk may cross; empty means every one. */
  relations: string[];
}

export const DEFAULT_GRAPH_REQUEST: Omit<GraphRequest, 'root'> = {
  select: null,
  depth: GRAPH_DEFAULT_DEPTH,
  maxNodes: GRAPH_DEFAULT_NODES,
  includeInferred: false,
  tag: null,
  relations: [],
};

/** The `graph.query` params for a request, with every optional key omitted when unset. */
export function graphQueryParams(request: GraphRequest): Record<string, unknown> {
  return {
    // A select is a different question from a walk: `root` is null and `depth`
    // is refused with it, so neither is sent as a number.
    ...(request.select !== null
      ? { root: null, select: request.select }
      : { root: request.root, depth: request.depth }),
    max_nodes: request.maxNodes,
    max_edges: maxEdgesFor(request.maxNodes),
    include_inferred: request.includeInferred,
    ...(request.tag !== null ? { tags: [request.tag] } : {}),
    ...(request.relations.length > 0 ? { relation_types: request.relations } : {}),
  };
}

/** Two requests are the same question when this is equal, whatever their key order. */
export function requestKey(request: GraphRequest): string {
  const { root, select, depth, maxNodes, includeInferred, tag, relations } = request;
  return JSON.stringify([root, select, depth, maxNodes, includeInferred, tag, relations]);
}

/** The loaded neighbourhood: every node and edge seen so far, and what the caps cut. */
export interface GraphData {
  /** Null on a whole-store select. */
  root: string | null;
  nodes: GraphNodeRow[];
  edges: GraphEdgeRow[];
  truncated: boolean;
  omittedNodes: number;
  omittedEdges: number;
  /** The neighbourhood that was drawn, read again: its nodes keep their places (D350). */
  inPlace?: true;
}

export function graphDataOf(result: GraphQueryResult): GraphData {
  return {
    root: result.root,
    nodes: result.nodes,
    edges: result.edges,
    truncated: result.truncated,
    omittedNodes: result.omitted_nodes,
    omittedEdges: result.omitted_edges,
  };
}

/**
 * Fold an expansion into what is on screen. A node or edge already there is
 * kept as it was; the merged graph never grows past `GRAPH_MAX_NODES`, and
 * whatever the cap refuses is counted as omitted, so truncation stays visible.
 */
export function mergeGraphData(current: GraphData, result: GraphQueryResult): GraphData {
  const nodes = [...current.nodes];
  const known = new Set(nodes.map((node) => node.id));
  let refused = 0;
  for (const node of result.nodes) {
    if (known.has(node.id)) continue;
    if (nodes.length >= GRAPH_MAX_NODES) {
      refused += 1;
      continue;
    }
    nodes.push(node);
    known.add(node.id);
  }
  const edges = [...current.edges];
  const seen = new Set(edges.map((edge) => edge.id));
  let dropped = 0;
  for (const edge of result.edges) {
    if (seen.has(edge.id)) continue;
    if (!known.has(edge.from) || !known.has(edge.to)) {
      dropped += 1;
      continue;
    }
    edges.push(edge);
    seen.add(edge.id);
  }
  const omittedNodes = current.omittedNodes + result.omitted_nodes + refused;
  const omittedEdges = current.omittedEdges + result.omitted_edges + dropped;
  return {
    root: current.root,
    nodes,
    edges,
    truncated: current.truncated || result.truncated || refused > 0 || dropped > 0,
    omittedNodes,
    omittedEdges,
  };
}

/**
 * Whether two readings draw the same picture, whatever their order. When a
 * node was last modified is not in it: that moves with writes nobody sees here.
 */
export function samePicture(a: GraphData, b: GraphData): boolean {
  const seen = ({ root, truncated, omittedNodes, omittedEdges, nodes, edges }: GraphData): string =>
    JSON.stringify([
      [root, truncated, omittedNodes, omittedEdges],
      nodes.map(({ id, label, summary, project, status }) => JSON.stringify([id, label, summary, project, status])).sort(),
      edges.map(({ id, relation, kind, confidence, source }) => JSON.stringify([id, relation, kind, confidence, source])).sort(),
    ]);
  return seen(a) === seen(b);
}

/** Replace one inferred edge with the structural link `link.add` made of it. */
export function promoteInGraphData(data: GraphData, inferredId: string, link: GraphEdgeRow): GraphData {
  return {
    ...data,
    edges: [...data.edges.filter((edge) => edge.id !== inferredId && edge.id !== link.id), link],
  };
}

/** The filters applied on screen, without a round trip. */
export interface GraphFilters {
  nodeTypes: GraphNodeType[];
  structural: boolean;
  inferred: boolean;
  project: string | null;
  status: string | null;
  /** `YYYY-MM-DD`, inclusive, compared against a node's `modified`. */
  modifiedAfter: string | null;
  modifiedBefore: string | null;
  /** 0–1; an inferred edge below it is hidden. Structural edges have no confidence. */
  minConfidence: number;
}

export const DEFAULT_GRAPH_FILTERS: GraphFilters = {
  nodeTypes: ['task', 'memory', 'annotation', 'project'],
  structural: true,
  inferred: true,
  project: null,
  status: null,
  modifiedAfter: null,
  modifiedBefore: null,
  minConfidence: 0,
};

/** Node attributes the model keeps; the renderer reads them, colours them and draws. */
export interface NodeAttrs {
  label: string;
  x: number;
  y: number;
  size: number;
  nodeType: GraphNodeType;
  project: string | null;
  status: string | null;
  modified: string | null;
  /** Pinned: excluded from layout moves and from filters. */
  fixed: boolean;
  hidden: boolean;
}

export interface EdgeAttrs {
  relation: string;
  kind: 'structural' | 'inferred';
  confidence: number | null;
  source: string;
  /** The Sigma program: `line` is solid, `dashed` is the inferred style. */
  type: 'line' | 'dashed';
  size: number;
  label: string | null;
  hidden: boolean;
}

export type GraphModel = Graph<NodeAttrs, EdgeAttrs>;

export function createGraphModel(): GraphModel {
  return new Graph<NodeAttrs, EdgeAttrs>({ type: 'directed', multi: true, allowSelfLoops: false });
}

/** Pinned node ids, with a saved position or null for "wherever it is now". */
export type GraphPins = Record<string, { x: number; y: number } | null>;

export function formatConfidence(confidence: number | null): string {
  return confidence === null ? '—' : confidence.toFixed(2);
}

/**
 * ForceAtlas2, synchronous and bounded: a fixed iteration count so the cost is
 * known up front (the performance test holds it to a budget). Pinned nodes
 * carry `fixed` and do not move.
 */
export function layoutGraphModel(graph: GraphModel, iterations = 60): void {
  if (graph.order < 2) return;
  forceAtlas2.assign(graph, {
    iterations,
    settings: { ...forceAtlas2.inferSettings(graph), barnesHutOptimize: graph.order > 200 },
  });
}

function withinDates(modified: string | null, filters: GraphFilters): boolean {
  // A node with no date (a project) is outside the window's subject, not outside
  // the window — the server's rule for `modified_after`/`modified_before`.
  if (modified === null) return true;
  const day = modified.slice(0, 10);
  if (filters.modifiedAfter !== null && day < filters.modifiedAfter) return false;
  if (filters.modifiedBefore !== null && day > filters.modifiedBefore) return false;
  return true;
}

/**
 * Is this node shown? Each filter narrows only the kind of node it is about
 * (a project has no status, a note has no project of its own), the way the
 * server's own filters do, and a pinned node is always shown.
 */
export function keepsNode(attrs: NodeAttrs, filters: GraphFilters): boolean {
  if (attrs.fixed) return true;
  if (!filters.nodeTypes.includes(attrs.nodeType)) return false;
  if (filters.project !== null && (attrs.nodeType === 'task' || attrs.nodeType === 'memory')) {
    if (attrs.project !== filters.project) return false;
  }
  if (filters.status !== null && attrs.nodeType === 'task' && attrs.status !== filters.status) return false;
  return withinDates(attrs.modified, filters);
}

export function keepsEdge(attrs: EdgeAttrs, filters: GraphFilters): boolean {
  if (attrs.kind === 'structural') return filters.structural;
  return filters.inferred && (attrs.confidence ?? 0) >= filters.minConfidence;
}

/**
 * Set `hidden` on every node and edge whose visibility changed, one at a time.
 * Not a batched update hinted `hidden`: Sigma repaints such a batch in place,
 * and throws on a node or edge added since its last frame, which has no place
 * in its buffers yet (#1113). An edge is hidden with either endpoint. Returns
 * what is left visible.
 */
export function applyGraphFilters(graph: GraphModel, filters: GraphFilters): { nodes: number; edges: number } {
  let nodes = 0;
  graph.forEachNode((id, attrs) => {
    const hidden = !keepsNode(attrs, filters);
    if (!hidden) nodes += 1;
    if (attrs.hidden !== hidden) graph.setNodeAttribute(id, 'hidden', hidden);
  });
  let edges = 0;
  graph.forEachEdge((id, attrs, _source, _target, sourceAttrs, targetAttrs) => {
    const hidden = sourceAttrs.hidden || targetAttrs.hidden || !keepsEdge(attrs, filters);
    if (!hidden) edges += 1;
    if (attrs.hidden !== hidden) graph.setEdgeAttribute(id, 'hidden', hidden);
  });
  return { nodes, edges };
}

/** Visible nodes whose label or summary contains `text`, root-first order kept. */
export function searchNodes(graph: GraphModel, data: GraphData, text: string): GraphNodeRow[] {
  const needle = text.trim().toLowerCase();
  if (needle === '') return [];
  return data.nodes.filter(
    (node) =>
      graph.hasNode(node.id) &&
      !graph.getNodeAttribute(node.id, 'hidden') &&
      (node.label.toLowerCase().includes(needle) || (node.summary ?? '').toLowerCase().includes(needle)),
  );
}

/** A root the user typed: a short id, a `<type>:<id>` reference, or a bare uuid. */
export function parseRootRef(text: string): string | number | null {
  const value = text.trim();
  if (value === '') return null;
  if (/^\d+$/.test(value)) return Number(value);
  if (/^(task|memory|annotation|project):.+/.test(value)) return value;
  if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(value)) return value;
  return null;
}

/** A built-in starting point: the request and filters it sets, nothing else. */
export interface GraphPreset {
  id: string;
  name: string;
  request: Partial<Omit<GraphRequest, 'root'>>;
  filters: Partial<GraphFilters>;
  /** `project` re-roots the view at the root's own project. */
  rootAt?: 'project';
}

/**
 * The PRD's focused presets. Blocked work and Orphans are `graph.query`'s
 * whole-store `select` (no root); every other preset walks from a root and so
 * says `select: null`, which is what takes the view back off a select.
 */
export const GRAPH_PRESETS: GraphPreset[] = [
  {
    id: 'around',
    name: 'Around this node',
    request: { select: null, depth: 2, includeInferred: false, relations: [] },
    filters: DEFAULT_GRAPH_FILTERS,
  },
  {
    id: 'related',
    name: 'Around this node, with inferred links',
    request: { select: null, depth: 2, includeInferred: true, relations: [] },
    filters: { ...DEFAULT_GRAPH_FILTERS, minConfidence: 0.3 },
  },
  {
    id: 'project-map',
    name: 'Project knowledge map',
    request: { select: null, depth: 2, includeInferred: false, relations: [] },
    filters: { ...DEFAULT_GRAPH_FILTERS, nodeTypes: ['project', 'task', 'memory'] },
    rootAt: 'project',
  },
  {
    id: 'decisions',
    name: 'Decision map',
    request: {
      select: null,
      depth: 3,
      includeInferred: false,
      relations: ['implements_decision', 'supersedes', 'references', 'contradicts', 'derived_from', 'has_annotation'],
    },
    filters: { ...DEFAULT_GRAPH_FILTERS, nodeTypes: ['task', 'memory', 'annotation'] },
  },
  {
    id: 'recent',
    name: 'Recently changed (7 days)',
    request: { select: null, depth: 2, includeInferred: false, relations: [] },
    filters: { ...DEFAULT_GRAPH_FILTERS, modifiedAfter: '@7d' },
  },
  {
    id: 'blocked',
    name: 'Blocked work',
    request: { select: 'blocked', includeInferred: false, relations: [] },
    filters: DEFAULT_GRAPH_FILTERS,
  },
  {
    id: 'orphans',
    name: 'Orphans',
    request: { select: 'orphans', includeInferred: false, relations: [] },
    filters: DEFAULT_GRAPH_FILTERS,
  },
];

/** `@7d` in a preset means "seven days before today", resolved when it is applied. */
export function resolvePresetFilters(filters: GraphFilters, today: Date): GraphFilters {
  if (filters.modifiedAfter !== '@7d') return filters;
  const since = new Date(today.getTime() - 7 * 24 * 60 * 60 * 1000);
  return { ...filters, modifiedAfter: since.toISOString().slice(0, 10) };
}
