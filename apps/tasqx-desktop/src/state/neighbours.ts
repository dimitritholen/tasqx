import { LINK_RELATIONS } from '../api/types';
import type { GraphNodeRow, GraphQueryResult, TaskDetail } from '../api/types';

/**
 * What stands next to one task (D329): its dependencies, as `task.get` answers
 * them, and its stored links, which only the graph names with a title. Pure,
 * so the pane renders rows and nothing in it reads an edge.
 */

export interface Neighbour {
  /** The row's identity: the edge, by its uuids, not its place in the list. */
  key: string;
  kind: 'blocked-by' | 'blocks' | 'link';
  /** How the row reads from this task: "blocked by", "references", "superseded by". */
  says: string;
  shortId: number | null;
  /** Null when only the id is known. */
  title: string | null;
  /** What the graph knows of the other end; null for a dependency it did not answer. */
  node: GraphNodeRow | null;
  /** The other end's own uuid; null while only its number is known. */
  id: string | null;
  /** The stored link's own id. */
  linkId: string | null;
}

/** Each relation from the end that holds the link, and from the end it points at. */
const SAYS: Record<string, readonly [out: string, back: string]> = {
  references: ['references', 'referenced by'],
  supersedes: ['supersedes', 'superseded by'],
  implements_decision: ['implements', 'implemented by'],
  derived_from: ['derived from', 'source of'],
  contradicts: ['contradicts', 'contradicted by'],
  duplicates: ['duplicates', 'duplicated by'],
  pins: ['pins', 'pinned by'],
};

/** A relation as a phrase; one this build does not know reads as it is stored. */
export function relationSays(relation: string, incoming: boolean): string {
  const [out, back] = SAYS[relation] ?? [relation, `${relation} (from)`];
  return incoming ? back : out;
}

/** The one graph read the pane makes: this task, one step out, along what the pane lists. */
export function neighbourQuery(task: TaskDetail): Record<string, unknown> {
  return { root: `task:${task.id}`, depth: 1, relation_types: ['depends_on', ...LINK_RELATIONS] };
}

/** `task:<uuid>` → `<uuid>`. */
function uuidOf(node: GraphNodeRow | null): string | null {
  return node === null ? null : node.id.slice(node.id.indexOf(':') + 1);
}

export function neighbours(task: TaskDetail, graph: GraphQueryResult | null): Neighbour[] {
  const nodes = new Map((graph?.nodes ?? []).map((node) => [node.id, node]));
  const tasks = new Map((graph?.nodes ?? []).filter((node) => node.type === 'task').map((node) => [node.short_id, node]));
  const unmet = new Map(task.unmet_blockers.map((blocker) => [blocker.short_id, blocker.title]));
  const dependency = (kind: 'blocked-by' | 'blocks', says: string, shortId: number): Neighbour => {
    const node = tasks.get(shortId) ?? null;
    const id = uuidOf(node);
    const title = node?.label ?? unmet.get(shortId) ?? null;
    return { key: `${kind}:${id ?? `#${shortId}`}`, kind, says, shortId, title, node, id, linkId: null };
  };

  const root = `task:${task.id}`;
  const links = (graph?.edges ?? [])
    // The answer also carries links between two of the neighbours; those are not this task's.
    .filter((edge) => edge.source === 'links' && (edge.from === root || edge.to === root))
    .map((edge): Neighbour => {
      const incoming = edge.to === root;
      const other = incoming ? edge.from : edge.to;
      const node = nodes.get(other) ?? null;
      return {
        key: edge.id,
        kind: 'link',
        says: relationSays(edge.relation, incoming),
        shortId: node?.short_id ?? null,
        title: node?.label ?? other,
        node,
        id: uuidOf(node),
        linkId: edge.id.replace(/^link:/, ''),
      };
    });

  // What still blocks leads; a blocker that is done no longer does, and says so.
  return [
    ...task.depends_on.filter((id) => unmet.has(id)).map((id) => dependency('blocked-by', 'blocked by', id)),
    ...task.blocks.map((id) => dependency('blocks', 'blocks', id)),
    ...task.depends_on.filter((id) => !unmet.has(id)).map((id) => dependency('blocked-by', 'was blocked by', id)),
    ...links,
  ];
}
