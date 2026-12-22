import { taskRow } from '../test/scripted';
import { buildSky, carryOver } from './sky';
import type { Sky } from './sky';

const tasks = (title: string, ...ids: number[]) => ids.map((id) => taskRow({ short_id: id, title, project: 'alpha', depends_on: id === 2 ? [1] : [] }));
const EMPTY: Sky = { nodes: [], links: [] };

/** The sky as the simulation leaves it: each node placed, each link holding its nodes. */
function simulated(sky: Sky): Sky {
  const byId = new Map(sky.nodes.map((node, at) => [node.id, Object.assign(node, { x: at, y: at * 2, z: at * 3 })]));
  for (const link of sky.links) Object.assign(link, { source: byId.get(link.source as string), target: byId.get(link.target as string) });
  return sky;
}

describe('a sky that is read again', () => {
  it('keeps the objects that were placed, holds them there and tells them what is new', () => {
    const drawn = simulated(carryOver(EMPTY, buildSky(tasks('Before', 1, 2)), false));
    const [star, first] = drawn.nodes;
    const [orbit] = drawn.links;
    const next = carryOver(drawn, buildSky(tasks('After', 1, 2, 3)), true);
    expect(next.nodes[0]).toBe(star);
    expect(next.nodes[1]).toBe(first);
    expect(first).toMatchObject({ name: '#1 After', x: 1, fx: 1, fy: 2, fz: 3 });
    expect(next.links[0]).toBe(orbit);
    expect(orbit!.source).toBe(first);
    // The one that came in is free to find its place.
    expect(next.nodes.find((node) => node.id === 't:3')).not.toHaveProperty('fx');
  });

  it('leaves out what is gone, and says that a blocker was closed', () => {
    const drawn = simulated(carryOver(EMPTY, buildSky(tasks('T', 1, 2, 3)), false));
    const closed = tasks('T', 1, 2).map((task) => (task.short_id === 1 ? { ...task, status: 'done' as const } : task));
    const next = carryOver(drawn, buildSky(closed), true);
    expect(next.nodes.map((node) => node.id)).toEqual(['p:alpha', 't:1', 't:2']);
    expect(next.links.filter((link) => link.kind === 'dep')).toEqual([expect.objectContaining({ open: false })]);
  });

  it('holds nothing while the layout is still finding its shape', () => {
    const drawn = simulated(carryOver(EMPTY, buildSky(tasks('T', 1)), false));
    expect(carryOver(drawn, buildSky(tasks('T', 1)), false).nodes[1]).not.toHaveProperty('fx');
  });
});
