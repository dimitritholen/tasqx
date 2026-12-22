import { useMemo } from 'react';

import type { TaskRow } from '../api/types';
import { buildDag, buildTreemap, layoutDag, layoutTreemap } from '../state/charts';
import { EmptyState } from '../ui/primitives';
import { DagChart, TreemapChart } from './ChartViews';
import { useUrgencyFull } from './UrgencyMeter';

export function Dag({ tasks, onSelect }: { tasks: TaskRow[]; onSelect(shortId: number): void }) {
  const layout = useMemo(() => layoutDag(buildDag(tasks)), [tasks]);
  if (layout.nodes.length === 0)
    return <EmptyState title="No dependencies" message="No task in this selection depends on, or blocks, another." />;
  return (
    <>
      <p className="viz-legend">
        <span>
          <i className="edge-key edge-key-open" aria-hidden="true" /> dashed: the blocker is still open
        </span>
        <span>
          <i className="edge-key edge-key-critical" aria-hidden="true" /> thick: the longest chain of open work
        </span>
      </p>
      <DagChart layout={layout} onSelect={onSelect} />
    </>
  );
}

export function Treemap({ tasks, onSelect }: { tasks: TaskRow[]; onSelect(shortId: number): void }) {
  const graded = useUrgencyFull() !== null;
  const root = useMemo(() => layoutTreemap(buildTreemap(tasks), 1000, 600), [tasks]);
  if (tasks.length === 0) return <EmptyState title="No tasks" message="Nothing to draw for this selection." />;
  return (
    <>
      <p className="viz-says">Area is the estimate, or 30 minutes when there is none.{graded && ' The stronger the colour, the more urgent.'}</p>
      <TreemapChart root={root} onSelect={onSelect} />
    </>
  );
}
