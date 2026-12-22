import { lazy, Suspense, useMemo, useState } from 'react';

import type { TaskRow } from '../api/types';
import { useTheme } from '../shell/theme';
import { projectName } from '../state/open';
import { buildSky } from '../state/sky';
import { EmptyState, Skeleton } from '../ui/primitives';
import { Figure, SelectButton } from './ChartViews';
import { hasWebGL } from './GraphCanvas';
import type { SkyColors } from './SkyChart';

// Its own chunk: three.js loads only when the Sky is opened.
const SkyChart = lazy(() => import('./SkyChart'));

function skyColors(): SkyColors {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  const muted = token('--color-muted', '#98A2B3');
  return {
    star: token('--color-warning', '#FFD60A'),
    status: {
      backlog: token('--color-purple', '#BF5AF2'),
      pending: muted,
      active: token('--color-accent', '#6AC4DC'),
      done: token('--color-success', '#32D74B'),
      cancelled: token('--color-border', '#2A313A'),
    },
    orbit: token('--color-border', '#2A313A'),
    open: token('--color-danger', '#FF453A'),
    closed: muted,
  };
}

export function SkyView({ tasks, view, onSelect }: { tasks: TaskRow[]; /** What the reader chose: the project, and whether done tasks are in. */ view: string; onSelect(shortId: number): void }) {
  const theme = useTheme();
  const data = useMemo(() => buildSky(tasks), [tasks]);
  // The tokens are read off the live document, so a theme change re-reads them.
  const colors = useMemo(() => (void theme, skyColors()), [theme]);
  const [failed, setFailed] = useState<string | null>(null);
  if (tasks.length === 0) return <EmptyState title="No tasks" message="Nothing to draw for this selection." />;
  const title = `Sky: ${tasks.length} tasks around ${data.nodes.length - tasks.length} project stars`;
  return (
    <>
      <p className="viz-says">Stars are projects; a task is bigger the more urgent it is. Moving dots run from an open blocker to what it blocks.</p>
      <Figure
        id="sky"
        title={title}
        table={
          <table aria-label="Tasks">
            <thead>
              <tr>
                <th scope="col">Task</th>
                <th scope="col">Project</th>
                <th scope="col">Status</th>
                <th scope="col">Urgency</th>
              </tr>
            </thead>
            <tbody>
              {tasks.map((task) => (
                <tr key={task.short_id}>
                  <td>
                    <SelectButton task={task} onSelect={onSelect} />
                  </td>
                  <td>{projectName(task.project)}</td>
                  <td>{task.status}</td>
                  <td>{task.urgency.toFixed(1)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        }
      >
        {hasWebGL() && failed === null ? (
          <Suspense fallback={<Skeleton />}>
            <div className="sky-frame" role="img" aria-label={title}>
              <SkyChart data={data} view={view} colors={colors} onSelect={onSelect} onFailed={setFailed} />
            </div>
          </Suspense>
        ) : (
          <EmptyState title="3D view unavailable" message={failed ?? 'This window has no WebGL. The data table below lists the same tasks.'} />
        )}
      </Figure>
    </>
  );
}
