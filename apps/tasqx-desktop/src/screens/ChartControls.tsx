import { useMemo } from 'react';

import type { TaskRow } from '../api/types';
import { updateQuery } from '../shell/router';
import { nameOf, optionOf, RANGES, scopeFrom, setScope, setWeeks } from './chartsRoute';

/** Over the drawing: which tasks are in it, and how far back it looks or what it leaves out. */
export function ChartControls({ tasks, option, weeks, includeDone }: { tasks: TaskRow[]; option: string; weeks: number | null; includeDone: boolean }) {
  const options = useMemo(() => {
    const all = tasks.map((task) => optionOf({ all: false, project: task.project }));
    // The chosen one stays on the list while its tasks load, or once it has none.
    const named = new Set([...all, option]);
    named.delete('all');
    return [...named].sort();
  }, [option, tasks]);
  return (
    <div className="chart-controls">
      <label className="chart-project">
        Project
        <select value={option} onChange={(event) => setScope(scopeFrom(event.target.value))}>
          <option value="all">All</option>
          {options.map((value) => (
            <option key={value} value={value}>
              {nameOf(scopeFrom(value))}
            </option>
          ))}
        </select>
      </label>
      {weeks !== null ? (
        <div role="group" aria-label="Time" className="segments">
          {RANGES.map((range) => (
            <button key={range.weeks} type="button" aria-pressed={range.weeks === weeks} onClick={() => setWeeks(range.weeks)}>
              {range.label}
            </button>
          ))}
        </div>
      ) : (
        <label className="chart-toggle">
          <input type="checkbox" checked={includeDone} onChange={(event) => updateQuery({ done: event.target.checked ? '1' : null })} /> Include closed and proposed
        </label>
      )}
    </div>
  );
}
