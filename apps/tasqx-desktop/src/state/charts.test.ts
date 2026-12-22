import { buildDag, buildTreemap, criticalPath, estimateMinutes, layoutDag, layoutTreemap } from './charts';
import { loadCharts, trackedAgainstEstimate } from './chartSet';
import { isOpen } from './open';
import { buildSky, SKY_STAR_CAP } from './sky';
import type { TreeNode } from './charts';
import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import { READ_LIMIT } from './panels';
import { taskRow } from '../test/scripted';

const t = (short_id: number, status: string, depends_on: number[] = [], extra = {}) =>
  taskRow({ short_id, status, depends_on, ...extra });

test('estimateMinutes reads ISO-8601 durations and falls back to 30', () => {
  expect(estimateMinutes('PT1H30M')).toBe(90);
  expect(estimateMinutes('PT45M')).toBe(45);
  expect(estimateMinutes('P1DT2H')).toBe(26 * 60);
  expect(estimateMinutes(null)).toBe(30);
  expect(estimateMinutes('nonsense')).toBe(30);
});

describe('dag', () => {
  const tasks = [t(1, 'done'), t(2, 'pending', [1]), t(3, 'pending', [2]), t(4, 'pending', [2]), t(5, 'pending'), t(6, 'pending', [9])];

  test('only tasks on an edge that stays inside the selection are nodes', () => {
    const dag = buildDag(tasks);
    expect(dag.nodes.map((n) => n.short_id).sort()).toEqual([1, 2, 3, 4]);
    expect(dag.edges).toEqual(
      expect.arrayContaining([
        { from: 1, to: 2 },
        { from: 2, to: 3 },
        { from: 2, to: 4 },
      ]),
    );
    expect(dag.edges).toHaveLength(3);
  });

  test('layout ranks left to right and never overlaps two nodes in a rank', () => {
    const layout = layoutDag(buildDag(tasks));
    const at = (id: number) => layout.nodes.find((n) => n.task.short_id === id)!;
    expect(at(1).x).toBeLessThan(at(2).x);
    expect(at(2).x).toBeLessThan(at(3).x);
    expect(at(3).x).toBe(at(4).x);
    expect(Math.abs(at(3).y - at(4).y)).toBeGreaterThanOrEqual(30);
    expect(layout.width).toBeGreaterThan(at(3).x);
    expect(layout.edges).toHaveLength(3);
  });

  test('the critical path is the longest chain of open tasks from an unblocked open root', () => {
    const open = [t(1, 'pending'), t(2, 'pending', [1]), t(3, 'pending', [2]), t(4, 'pending', [1]), t(5, 'done')];
    const { path } = criticalPath(buildDag(open));
    expect([...path]).toEqual([1, 2, 3]);
  });

  test('a cycle does not hang the layout', () => {
    const cyc = [t(1, 'pending', [2]), t(2, 'pending', [1])];
    expect(layoutDag(buildDag(cyc)).nodes).toHaveLength(2);
  });
});

describe('treemap', () => {
  const tasks = [
    t(1, 'pending', [], { project: 'a', tags: ['x'], estimate: 'PT1H' }),
    t(2, 'active', [], { project: 'a', tags: ['x'] }),
    t(3, 'pending', [], { project: 'a', tags: [] }),
    t(4, 'done', [], { project: null, tags: ['y'], estimate: 'PT2H' }),
  ];

  test('groups project then first tag then task, with the estimate as value', () => {
    const root = buildTreemap(tasks);
    expect(root.children?.map((c) => c.name).sort()).toEqual(['(no project)', 'a']);
    const a = root.children!.find((c) => c.name === 'a')!;
    expect(a.children!.map((c) => c.name).sort()).toEqual(['untagged', 'x']);
    const x = a.children!.find((c) => c.name === 'x')!;
    expect(x.children!.map((c) => c.value)).toEqual([60, 30]);
    expect(a.value).toBe(120);
    expect(root.value).toBe(240);
  });

  test('a project that is named like the absence of one stays its own', () => {
    const named = [t(1, 'pending', [], { project: 'no project' }), t(2, 'pending', [], { project: null })];
    expect(buildTreemap(named).children).toHaveLength(2);
    expect(buildSky(named).nodes.filter((node) => node.task === undefined)).toHaveLength(2);
  });

  test('a proposal is not open work, but still holds up what depends on it', () => {
    const tasks = [t(1, 'triage'), t(2, 'pending', [1])];
    expect(tasks.map(isOpen)).toEqual([false, true]);
    expect(layoutDag(buildDag(tasks)).edges[0]).toMatchObject({ blockerOpen: true });
  });

  test('layout tiles children inside their parent and area follows value', () => {
    const root = layoutTreemap(buildTreemap(tasks), 800, 400);
    const walk = (n: TreeNode, f: (n: TreeNode) => void) => {
      f(n);
      n.children?.forEach((c) => walk(c, f));
    };
    walk(root, (n) => {
      for (const c of n.children ?? []) {
        expect(c.x0).toBeGreaterThanOrEqual(n.x0 - 1e-6);
        expect(c.y0).toBeGreaterThanOrEqual(n.y0 - 1e-6);
        expect(c.x1).toBeLessThanOrEqual(n.x1 + 1e-6);
        expect(c.y1).toBeLessThanOrEqual(n.y1 + 1e-6);
      }
    });
    const leaves: TreeNode[] = [];
    walk(root, (n) => n.task && leaves.push(n));
    const by = (id: number) => leaves.find((l) => l.task!.short_id === id)!;
    const area = (n: TreeNode) => (n.x1 - n.x0) * (n.y1 - n.y0);
    expect(area(by(1))).toBeGreaterThan(area(by(2)));
  });
});

describe('the flow chart reads', () => {
  const day = new Date(2026, 11, 1).getTime();
  const client = (events: () => unknown) =>
    ({
      supportsParam: () => true,
      request: async (method: string) => (method === 'event.list' ? events() : { tasks: [t(1, 'pending')], next_offset: null }),
    }) as unknown as ApiClient;
  const rows = (count: number) => ({ events: Array.from({ length: count }, (_, at) => ({ id: String(at) })) });

  test('tasks and events land as one set, and a full event read is one that was cut', async () => {
    expect(await loadCharts(client(() => rows(3)), day, true)).toMatchObject({ tasks: [{ short_id: 1 }], events: { cut: false } });
    expect(await loadCharts(client(() => rows(READ_LIMIT)), day, true)).toMatchObject({ events: { cut: true } });
  });

  test('without its events the first set still has its tasks; a later one is refused, so the whole one before it stays', async () => {
    const down = client(() => {
      throw new ApiError('internal', 'disk full');
    });
    expect(await loadCharts(down, day, true)).toMatchObject({ tasks: [{ short_id: 1 }], events: { code: 'internal' } });
    await expect(loadCharts(down, day, false)).rejects.toMatchObject({ code: 'internal' });
  });
});

test('time against the estimate takes the figure the daemon gave, adds only what ran since it answered, and leaves out what has no limit or no time on it', () => {
  const answered = Date.parse('2026-12-21T12:00:00Z');
  const now = Date.parse('2026-12-21T12:30:00Z');
  const rows = [
    t(1, 'active', [], { estimate: 'PT1H', tracked: 'PT1H', active_since: '2026-12-21T11:00:00Z' }),
    t(2, 'pending', [], { estimate: 'P1D', tracked: 'PT6H' }),
    t(3, 'pending', [], { tracked: 'PT6H' }),
    t(4, 'pending', [], { estimate: 'PT6H' }),
    t(5, 'done', [], { estimate: 'PT1H', tracked: 'PT6H' }),
  ];
  expect(trackedAgainstEstimate(rows, answered, now).map(({ task, tracked, estimate }) => [task.short_id, tracked / 3600, estimate / 3600])).toEqual([
    [1, 1.5, 1],
    [2, 6, 24],
  ]);
});

describe('sky', () => {
  const tasks = [
    t(1, 'done', [], { project: 'a', urgency: 0.2 }),
    t(2, 'pending', [1], { project: 'a', urgency: 9 }),
    t(3, 'pending', [2, 99], { project: 'b', urgency: 3 }),
  ];

  test('a star per project sized by its open tasks, a node per task sized by urgency', () => {
    const { nodes } = buildSky(tasks);
    expect(nodes.filter((n) => !n.task).map((n) => [n.id, n.val])).toEqual([['p:a', 7], ['p:b', 7]]);
    expect(nodes.find((n) => n.id === 't:2')?.val).toBe(9);
    expect(nodes.find((n) => n.id === 't:1')?.val).toBe(1);
  });

  test('orbit links to the star, dependency links only between tasks on screen', () => {
    const { links } = buildSky(tasks);
    expect(links.filter((l) => l.kind === 'orbit')).toHaveLength(3);
    expect(links.filter((l) => l.kind === 'dep')).toEqual([
      { source: 't:1', target: 't:2', kind: 'dep', open: false },
      { source: 't:2', target: 't:3', kind: 'dep', open: true },
    ]);
  });

  test('a star never grows past the cap', () => {
    const many = Array.from({ length: 200 }, (_, i) => t(i + 1, 'pending', [], { project: 'big' }));
    expect(buildSky(many).nodes.find((n) => n.id === 'p:big')?.val).toBe(SKY_STAR_CAP);
  });
});
