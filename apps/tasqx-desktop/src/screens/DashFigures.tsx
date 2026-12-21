import { useMemo } from 'react';

import type { TaskRow } from '../api/types';
import { DoneColumns } from '../charts/DoneColumns';
import { ProjectBars } from '../charts/ProjectBars';
import type { ProjectLoad } from '../charts/ProjectBars';
import { formatRoute } from '../shell/router';
import { lastDays } from '../state/days';
import { isOverdue } from '../state/due';
import { dailyCounts } from '../state/history';
import { isOpen } from '../state/open';
import { PANEL_DAYS } from '../state/panels';
import type { DashSet } from '../state/panels';

/** Projects named before the rest become a link, so what was done stays in sight beside the queue. */
const PROJECTS_SHOWN = 5;

/** Open work per project, the fullest first. */
export function projectLoads(tasks: TaskRow[], at: number): ProjectLoad[] {
  const loads = new Map<string | null, ProjectLoad>();
  for (const row of tasks.filter(isOpen)) {
    const load = loads.get(row.project) ?? { project: row.project, open: 0, blocked: 0, late: 0 };
    loads.set(row.project, load);
    load.open += 1;
    if (row.blocked) load.blocked += 1;
    if (isOverdue(row, at)) load.late += 1;
  }
  return [...loads.values()].sort((a, b) => b.open - a.open || (a.project ?? '~').localeCompare(b.project ?? '~'));
}

const TOO_MANY = <p className="panel-none">More than 10,000 tasks: too many to count here.</p>;

export function Projects({ set }: { set: DashSet }) {
  const loads = useMemo(() => projectLoads(set.tasks, set.at), [set]);
  if (set.cards === null) return TOO_MANY;
  if (loads.length === 0) return <p className="panel-none">No open work in any project.</p>;
  const more = loads.length - PROJECTS_SHOWN;
  return (
    <>
      <ProjectBars rows={loads.slice(0, PROJECTS_SHOWN)} />
      {more > 0 && (
        <a className="panel-link" href={formatRoute({ screen: 'projects', query: {} })}>
          {more} more with open work →
        </a>
      )}
    </>
  );
}

export function DonePerDay({ set }: { set: DashSet }) {
  const days = useMemo(() => lastDays(set.at, PANEL_DAYS), [set]);
  const counts = useMemo(() => dailyCounts(set.tasks.map((row) => row.completed), days), [set, days]);
  if (set.cards === null) return TOO_MANY;
  if (counts.every((n) => n === 0)) return <p className="panel-none">Nothing was finished in the last {PANEL_DAYS} days.</p>;
  return (
    <>
      <DoneColumns days={days} counts={counts} now={set.at} />
      <p className="panel-none">The average is of the {PANEL_DAYS - 1} days before today.</p>
    </>
  );
}
