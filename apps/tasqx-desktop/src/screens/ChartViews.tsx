import type { ReactNode } from 'react';

import type { TaskRow } from '../api/types';
import { DAG_NODE, estimateMinutes, urgencyOpacity } from '../state/charts';
import type { DagLayout, TreeNode } from '../state/charts';
import { useUrgencyFull } from './UrgencyMeter';

/**
 * The dependency graph and the treemap of the Charts screen (#741). Each is a figure: the
 * drawing carries a title, and the same numbers sit in a data table under it,
 * which is also how a keyboard reaches a treemap cell. Colours come
 * from the status tokens through the `chart-*` classes in screens/chart-views.css.
 */

const label = (task: TaskRow) => `#${task.short_id} ${task.title}`;
const detail = (task: TaskRow) =>
  `${label(task)}\n${task.status} · priority ${task.priority ?? '-'} · urgency ${task.urgency.toFixed(1)}` +
  (task.estimate ? ` · est ${task.estimate}` : '') +
  (task.tags.length ? `\n${task.tags.join(', ')}` : '');

export function Figure({ id, title, children, table }: { id: string; title: string; children: ReactNode; table: ReactNode }) {
  return (
    <figure className="chart" aria-labelledby={`${id}-cap`}>
      <figcaption className="sr-only" id={`${id}-cap`}>
        {title}
      </figcaption>
      {children}
      <details className="viz-data chart-data">
        <summary>Data table</summary>
        <div className="viz-data-scroll">{table}</div>
      </details>
    </figure>
  );
}

export function SelectButton({ task, onSelect }: { task: TaskRow; onSelect(shortId: number): void }) {
  return (
    <button type="button" className="link-btn" onClick={() => onSelect(task.short_id)}>
      {label(task)}
    </button>
  );
}

// ---- DAG ------------------------------------------------------------------

export function DagChart({ layout, onSelect }: { layout: DagLayout; onSelect(shortId: number): void }) {
  const { width: w, height: h } = DAG_NODE;
  const title = `Dependency graph: ${layout.nodes.length} tasks, critical path ${layout.critical} deep`;
  const byId = new Map(layout.nodes.map((n) => [n.task.short_id, n.task]));
  return (
    <Figure
      id="dag"
      title={title}
      table={
        <table aria-label="Dependencies">
          <thead>
            <tr>
              <th scope="col">Blocker</th>
              <th scope="col">Blocked task</th>
              <th scope="col">On critical path</th>
            </tr>
          </thead>
          <tbody>
            {layout.edges.map((edge) => (
              <tr key={`${edge.from}-${edge.to}`}>
                <td>
                  <SelectButton task={byId.get(edge.from) as TaskRow} onSelect={onSelect} />
                </td>
                <td>
                  <SelectButton task={byId.get(edge.to) as TaskRow} onSelect={onSelect} />
                </td>
                <td>{edge.critical ? 'yes' : ''}</td>
              </tr>
            ))}
          </tbody>
        </table>
      }
    >
      <div className="chart-scroll">
        <svg role="group" aria-label={title} width={layout.width} height={layout.height}>
          <defs>
            <marker id="dag-arrow" viewBox="0 0 10 10" refX="10" refY="5" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse" orient="auto">
              <path d="M0,0L10,5L0,10z" className="chart-arrow" />
            </marker>
          </defs>
          {layout.edges.map((edge) => (
            <path
              key={`${edge.from}-${edge.to}`}
              d={edge.path}
              className={['dag-edge', edge.blockerOpen && 'dag-open', edge.critical && 'dag-critical'].filter(Boolean).join(' ')}
              markerEnd="url(#dag-arrow)"
            />
          ))}
          {layout.nodes.map(({ task, x, y }) => (
            <g
              key={task.short_id}
              className="dag-node"
              data-status={task.status}
              transform={`translate(${x},${y})`}
              role="button"
              tabIndex={0}
              aria-label={detail(task).replace('\n', ', ')}
              onClick={() => onSelect(task.short_id)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault();
                  onSelect(task.short_id);
                }
              }}
            >
              <title>{detail(task)}</title>
              <rect width={w} height={h} rx={6} className="dag-box" />
              <rect width={4} height={h} rx={2} className="dag-rail" />
              <text x={10} y={19}>
                {cut(label(task), 34)}
              </text>
            </g>
          ))}
        </svg>
      </div>
    </Figure>
  );
}

// ---- Treemap --------------------------------------------------------------

/** `text` in at most `chars` characters, ending in … when some of it is gone. */
export const cut = (text: string, chars: number): string =>
  text.length <= chars ? text : `${text.slice(0, Math.max(0, chars - 1)).trimEnd()}…`;

const TREE = { width: 1000, height: 600 } as const;

function* walk(n: TreeNode, depth = 0): Generator<[TreeNode, number]> {
  yield [n, depth];
  for (const c of n.children ?? []) yield* walk(c, depth + 1);
}

function TreemapTable({ root, onSelect }: { root: TreeNode; onSelect(shortId: number): void }) {
  return (
    <table aria-label="Tasks by project and tag">
      <thead>
        <tr>
          <th scope="col">Project</th>
          <th scope="col">Tag</th>
          <th scope="col">Task</th>
          <th scope="col">Estimate (min)</th>
          <th scope="col">Urgency</th>
        </tr>
      </thead>
      <tbody>
        {(root.children ?? []).flatMap((project) =>
          (project.children ?? []).flatMap((tag) =>
            (tag.children ?? []).map((leaf) => (
              <tr key={(leaf.task as TaskRow).short_id}>
                <td>{project.name}</td>
                <td>{tag.name}</td>
                <td>
                  <SelectButton task={leaf.task as TaskRow} onSelect={onSelect} />
                </td>
                <td>{estimateMinutes((leaf.task as TaskRow).estimate)}</td>
                <td>{(leaf.task as TaskRow).urgency.toFixed(1)}</td>
              </tr>
            )),
          ),
        )}
      </tbody>
    </table>
  );
}

export function TreemapChart({ root, onSelect }: { root: TreeNode; onSelect(shortId: number): void }) {
  const full = useUrgencyFull();
  const nodes = [...walk(root)].filter(([, depth]) => depth > 0);
  const title = `Treemap: ${nodes.filter(([n]) => n.task).length} tasks by project and tag, area is estimate${full === null ? '' : ', opacity is urgency'}`;
  return (
    <Figure
      id="tree"
      title={title}
      table={<TreemapTable root={root} onSelect={onSelect} />}
    >
      <svg viewBox={`0 0 ${TREE.width} ${TREE.height}`} role="img" aria-label={title} className="chart-svg">
        <title>{title}</title>
        {nodes.map(([n, depth]) => {
          const [cw, ch] = [n.x1 - n.x0, n.y1 - n.y0];
          const task = n.task;
          return (
            <g key={task ? `t${task.short_id}` : `${depth}-${n.x0}-${n.y0}-${n.name}`} transform={`translate(${n.x0},${n.y0})`}>
              <rect
                width={cw}
                height={ch}
                className={task ? 'tree-leaf' : depth === 1 ? 'tree-project' : 'tree-tag'}
                data-status={task?.status}
                opacity={task ? urgencyOpacity(task.urgency, full) : 1}
                onClick={task ? () => onSelect(task.short_id) : undefined}
              >
                <title>{task ? detail(task) : `${n.name} · ${n.value} min est · ${[...walk(n)].filter(([l]) => l.task).length} tasks`}</title>
              </rect>
              {!task && cw > 28 && (
                <text x={4} y={12} className="chart-key">
                  {cut(n.name, Math.floor((cw - 4) / 7))}
                </text>
              )}
              {task && cw > 60 && ch > 20 && (
                <>
                  <rect x={1} y={1} width={cw - 2} height={15} className="tree-band" />
                  <text x={4} y={12} className="tree-label">
                    {cut(n.name, Math.floor((cw - 6) / 6.5))}
                  </text>
                </>
              )}
            </g>
          );
        })}
      </svg>
    </Figure>
  );
}
