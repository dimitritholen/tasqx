import type { TaskRow } from '../api/types';
import { isOpen, isUnfinished, projectName } from './open';

/** What the Sky draws (#741): pure, like the other pictures in `charts.ts`. */

/** A project star is capped, or one huge node pushes every task off-camera. */
export const SKY_STAR_CAP = 60;
/** Even an empty project is a visible star. */
const STAR_BASE = 6;

export interface SkyNode {
  id: string;
  name: string;
  /** Sphere volume: a star's open count plus a base (capped), a task's urgency (at least 1). */
  val: number;
  task?: TaskRow;
  /** Where the simulation put it. */
  x?: number;
  y?: number;
  z?: number;
}
export interface SkyLink {
  /** A node id, and that node once the simulation has the link. */
  source: string | SkyNode;
  target: string | SkyNode;
  kind: 'orbit' | 'dep';
  /** A dependency whose blocker is still open. */
  open: boolean;
}

export interface Sky {
  nodes: SkyNode[];
  links: SkyLink[];
}

/** Projects as stars, tasks orbiting them, dependencies between the tasks. */
export function buildSky(tasks: TaskRow[]): Sky {
  const star = (project: string | null) => (project === null ? 'none' : `p:${project}`);
  const stars = new Map<string | null, number>();
  for (const task of tasks) stars.set(task.project, (stars.get(task.project) ?? 0) + (isOpen(task) ? 1 : 0));
  const nodes: SkyNode[] = [...stars].map(([name, open]) => ({
    id: star(name),
    name: projectName(name),
    val: Math.min(SKY_STAR_CAP, STAR_BASE + open),
  }));
  const links: SkyLink[] = [];
  const open = new Map(tasks.map((t) => [t.short_id, isUnfinished(t)]));
  for (const task of tasks) {
    nodes.push({ id: `t:${task.short_id}`, name: label(task), val: Math.max(1, task.urgency), task });
    links.push({ source: `t:${task.short_id}`, target: star(task.project), kind: 'orbit', open: false });
    for (const dep of task.depends_on ?? []) {
      if (open.has(dep)) links.push({ source: `t:${dep}`, target: `t:${task.short_id}`, kind: 'dep', open: open.get(dep) === true });
    }
  }
  return { nodes, links };
}

const endOf = (end: string | SkyNode) => (typeof end === 'string' ? end : end.id);
const linkKey = ({ kind, source, target }: SkyLink) => `${kind} ${endOf(source)} ${endOf(target)}`;

/**
 * `next` in the objects `drawn` is made of, which the simulation has placed: a
 * star or a task that stays keeps its place, its sphere and its particles, and
 * says what is new about it (D350). Once the picture has `settled` they are
 * held there, so only what came in still moves.
 */
export function carryOver(drawn: Sky, next: Sky, settled: boolean): Sky {
  const nodes = new Map(drawn.nodes.map((node) => [node.id, node]));
  const links = new Map(drawn.links.map((link) => [linkKey(link), link]));
  const heldAt = ({ x, y, z }: SkyNode) => (settled ? { fx: x, fy: y, fz: z } : {});
  return {
    nodes: next.nodes.map((node) => {
      const known = nodes.get(node.id);
      return known === undefined ? { ...node } : Object.assign(known, node, heldAt(known));
    }),
    links: next.links.map((link) => {
      const known = links.get(linkKey(link));
      return known === undefined ? { ...link } : Object.assign(known, { open: link.open });
    }),
  };
}

const label = (task: TaskRow) => `#${task.short_id} ${task.title}`;
